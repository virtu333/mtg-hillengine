//! Turns compiled definitions back into syntax trees: the migration path
//! from Rust-authored cards to the DSL, and a check that the DSL can
//! express every definition the engine holds.

use antikythera_core::card::{
    AbilityDef, Affects as CoreAffects, CardDef, CardPool, CardType, ChoiceKind as CoreChoiceKind,
    Cost as CoreCost, Effect as CoreEffect, KeywordSet, Modification, ObjFilter,
    Recipient as CoreRecipient, ReplacementAbility, Replaces as CoreReplaces,
    SacCost as CoreSacCost, StaticCondition, Supertype, SupertypeSet, TargetSpec,
    TriggerObj as CoreTriggerObj, TriggerSpec, TurnCount, TurnEvent, TurnWho, TypeSet,
};
use antikythera_core::mana::{Color, ColorSet};

use crate::ast::{
    Ability, Affects, Card, ChoiceKind, Cost, Effect, Except, Filter, Kind, Mod, Mode, Recipient,
    Replacement, Replaces, Restrict, SacCost, Sentence, StaticCond, Target, Trigger, TriggerObj,
};

const ALL_TYPES: [CardType; 9] = [
    CardType::Artifact,
    CardType::Battle,
    CardType::Creature,
    CardType::Enchantment,
    CardType::Instant,
    CardType::Kindred,
    CardType::Land,
    CardType::Planeswalker,
    CardType::Sorcery,
];

const ALL_SUPERTYPES: [Supertype; 4] = [
    Supertype::Basic,
    Supertype::Legendary,
    Supertype::Snow,
    Supertype::World,
];

fn types(t: TypeSet) -> Vec<CardType> {
    ALL_TYPES.into_iter().filter(|x| t.contains(*x)).collect()
}

fn supertypes(t: SupertypeSet) -> Vec<Supertype> {
    ALL_SUPERTYPES
        .into_iter()
        .filter(|x| t.contains(*x))
        .collect()
}

/// The card types of a set, in the card language's order.
fn card_types(t: TypeSet) -> Vec<CardType> {
    crate::render::CARD_TYPES
        .into_iter()
        .filter(|c| t.contains(*c))
        .collect()
}

/// A turn count's condition (`StaticCondition::Happened`) as the card
/// language words it.
#[allow(clippy::too_many_lines)] // one arm per kind of event
fn happened(count: &TurnCount, cmp: antikythera_core::card::Cmp, n: u32) -> StaticCond {
    use antikythera_core::card::Cmp;
    // A count the card language words by its own phrase: the new kinds,
    // and the older ones' "N or more".
    if let Some(what) = crate::ast::Tally::of(count)
        && cmp == Cmp::AtLeast
        && (n != 1
            || matches!(
                count.kind,
                TurnEvent::Exiled
                    | TurnEvent::CreatureExiled
                    | TurnEvent::CreatureCardToGraveyard
                    | TurnEvent::DamageSource
                    | TurnEvent::LoyaltyActivated
                    | TurnEvent::LegendaryCombatDamaged
                    | TurnEvent::LibraryToGraveyard
                    | TurnEvent::ArtifactToGraveyard
                    | TurnEvent::RedNoncombatDamage
                    | TurnEvent::Dilemmas
                    | TurnEvent::ReturnedToHand
                    | TurnEvent::PlayedFromExile
                    | TurnEvent::DamagedByCreature
                    | TurnEvent::CreatureSpellCounteredByOpponent
                    | TurnEvent::NoncreatureDestroyedByOpponent
            )
            || (count.kind, count.who) == (TurnEvent::Attacked, TurnWho::Anyone))
    {
        return StaticCond::Tally { what, n };
    }
    match (count.kind, count.who, cmp, n) {
        (TurnEvent::LifeGained, TurnWho::You, Cmp::AtLeast, 1) => {
            StaticCond::GainedLifeThisTurn { or_lost: false }
        }
        (TurnEvent::LifeGained, _, _, n) => StaticCond::LifeGainedThisTurn(n),
        (TurnEvent::LifeLost, who, Cmp::AtLeast, n) if n > 1 => {
            StaticCond::LifeLostAtLeast { who, n }
        }
        (TurnEvent::LifeLost, TurnWho::You, ..) => StaticCond::LostLifeThisTurn { gained: false },
        (TurnEvent::LifeLost, ..) => StaticCond::OpponentLostLifeThisTurn,
        (TurnEvent::Damaged, ..) => StaticCond::OpponentDamagedThisTurn,
        (TurnEvent::DamageTaken, TurnWho::You, _, n) => StaticCond::YouDamageThisTurn(n),
        (TurnEvent::DamageTaken, _, _, n) => StaticCond::OpponentDamageThisTurn(n),
        (TurnEvent::CombatDamageTaken, ..) => unreachable!("only a player's, as an `Or`"),
        (TurnEvent::RedNoncombatDamage | TurnEvent::Dilemmas, ..) => {
            unreachable!("only as a tally")
        }
        (
            TurnEvent::Waterbent | TurnEvent::Earthbent | TurnEvent::Firebent | TurnEvent::Airbent,
            ..,
        ) => unreachable!("only all four together"),
        (TurnEvent::NoncombatDamaged, ..) => {
            StaticCond::OpponentNoncombatDamagedThisTurn { was: false }
        }
        (TurnEvent::CreatureEntered, TurnWho::You, _, 1) => {
            StaticCond::CreatureEnteredThisTurn { other: count.other }
        }
        (TurnEvent::CreatureEntered, who, _, n) => StaticCond::CreaturesEnteredThisTurn {
            n: u8::try_from(n).unwrap_or(u8::MAX),
            opponent: who == TurnWho::Opponent,
        },
        (TurnEvent::NonlandEntered, _, _, n) => StaticCond::NonlandEnteredThisTurn(n),
        (TurnEvent::LandEntered, ..) => StaticCond::LandEnteredThisTurn,
        (TurnEvent::ArtifactEntered, ..) => StaticCond::ArtifactEnteredThisTurn,
        (TurnEvent::FaceDownEntered, ..) => StaticCond::FaceDownEnteredThisTurn,
        (TurnEvent::TurnedFaceUp, ..) => StaticCond::TurnedFaceUpThisTurn,
        (TurnEvent::PermanentLeft, ..) => StaticCond::PermanentLeftThisTurn { controlled: false },
        (TurnEvent::Died, TurnWho::Anyone, _, 1) => StaticCond::CreatureDiedThisTurn,
        (TurnEvent::Died, who, _, n) => StaticCond::CreaturesDied { n, who },
        (TurnEvent::ToGraveyard, TurnWho::You, ..) => {
            StaticCond::PutIntoYourGraveyardThisTurn(card_types(count.types))
        }
        (TurnEvent::ToGraveyard, ..) => {
            StaticCond::PutIntoGraveyardThisTurn(card_types(count.types))
        }
        // Only as void's (an `Or` of both).
        (TurnEvent::NonlandLeft | TurnEvent::Warped, ..) => StaticCond::Void,
        (TurnEvent::CreatureLeft, ..) => unreachable!("only counted"),
        (TurnEvent::Drew, _, _, n) => StaticCond::CardsDrawnThisTurn(n),
        (TurnEvent::Discarded, ..) => StaticCond::DiscardedThisTurn,
        (TurnEvent::Descended, ..) => StaticCond::DescendedThisTurn,
        (TurnEvent::PlayedNotFromHand, ..) => StaticCond::PlayedNotFromHandThisTurn,
        (TurnEvent::LeftGraveyard, ..) => StaticCond::LeftGraveyardThisTurn,
        (TurnEvent::CardToGraveyard, ..) => {
            StaticCond::CardToGraveyardThisTurn(card_types(count.types))
        }
        (TurnEvent::Sacrificed, ..) => StaticCond::SacrificedThisTurn(card_types(count.types)),
        (TurnEvent::Scried | TurnEvent::Surveilled, ..) => StaticCond::SurveilledThisTurn,
        (TurnEvent::Crime, ..) => StaticCond::CrimeThisTurn,
        (TurnEvent::PlusCountersOn, ..) => StaticCond::CounterPutThisTurn,
        (TurnEvent::PlusCountersBy, ..) => StaticCond::PutCounterThisTurn,
        (TurnEvent::CountersOnCreatureBy, ..) => StaticCond::PutAnyCounterThisTurn,
        (TurnEvent::Attacked, ..) => StaticCond::AttackedThisTurn,
        (TurnEvent::Equipped, ..) => unreachable!("only the first equip ability"),
        (TurnEvent::AssassinDamage, ..) => unreachable!("only freerunning's alternative cost"),
        (TurnEvent::TokenEvents, ..) => unreachable!("only a token replacement's \"first time\""),
        (TurnEvent::CoinFlips, ..) => unreachable!("only a coin-flip replacement's \"first time\""),
        (TurnEvent::CombatAttacked, ..) => unreachable!("only a filtered count"),
        (TurnEvent::ExhaustActivated, ..) => unreachable!("only Elvish Refueler's permission"),
        (TurnEvent::Entered, ..) => unreachable!("only with a filter"),
        (TurnEvent::Searched, ..) => StaticCond::OpponentDid {
            what: crate::ast::OppDid::Searched,
            filter: None,
            n,
        },
        (TurnEvent::Cast, _, Cmp::Exactly, n) => StaticCond::SpellNumber(n + 1),
        (TurnEvent::Cast, TurnWho::Opponent, Cmp::AtLeast, 1) => StaticCond::OpponentCastThisTurn,
        (TurnEvent::Cast, ..) => StaticCond::NoSpellsCastThisTurn { from_hand: false },
        (TurnEvent::CastFromHand, ..) => StaticCond::NoSpellsCastThisTurn { from_hand: true },
        (
            TurnEvent::Exiled
            | TurnEvent::CreatureExiled
            | TurnEvent::CreatureCardToGraveyard
            | TurnEvent::DamageSource
            | TurnEvent::LoyaltyActivated
            | TurnEvent::LegendaryCombatDamaged
            | TurnEvent::LibraryToGraveyard
            | TurnEvent::ArtifactToGraveyard
            | TurnEvent::PlusCountersOnOwnCreatures
            | TurnEvent::ExcessDamaged
            | TurnEvent::PlayedFromExile
            | TurnEvent::DamagedByCreature
            | TurnEvent::CreatureSpellCounteredByOpponent
            | TurnEvent::NoncreatureDestroyedByOpponent
            | TurnEvent::ReturnedToHand,
            ..,
        ) => unreachable!("worded as a tally"),
    }
}

fn colors(c: ColorSet) -> Vec<Color> {
    c.iter().collect()
}

fn keywords(k: KeywordSet) -> Vec<antikythera_core::card::Keyword> {
    k.iter()
        .filter(|k| {
            *k != antikythera_core::card::Keyword::ProtectionFromFilter
                && *k != antikythera_core::card::Keyword::HexproofFromFilter
        })
        .collect()
}

#[allow(clippy::too_many_lines)] // one field per line of the card
pub fn decompile(pool: &CardPool, def: &CardDef) -> Card {
    let d = Decompiler { pool };
    Card {
        kind: if def.token {
            Kind::Token
        } else if def.emblem {
            Kind::Emblem
        } else {
            Kind::Card
        },
        name: def.name.clone(),
        display_name: None,
        layout: antikythera_core::card::Layout::Normal,
        faces: Vec::new(),
        counts: Vec::new(),
        oracle_id: None,
        cost: def.mana_cost.clone(),
        color_indicator: def.color_indicator.map(colors),
        supertypes: supertypes(def.supertypes),
        types: types(def.types),
        subtypes: def.subtypes.clone(),
        pt: match (def.power, def.toughness) {
            (Some(p), Some(t)) => Some((p, t)),
            _ => None,
        },
        loyalty: (def.loyalty > 0).then_some(def.loyalty),
        defense: (def.defense > 0).then_some(def.defense),
        keywords: keywords(def.keywords),
        additional: (def.additional != CoreCost::default()).then(|| d.cost(&def.additional)),
        additional_or: def.additional_or.as_deref().map(|c| d.cost(c)),
        optional_cost: def.optional_cost.as_deref().map(|c| d.cost(c)),
        hand_exile_less: def
            .hand_exile_less
            .as_deref()
            .map(|(f, n)| (d.filter(f), *n)),
        alt_cost: def.alt_cost.as_deref().map(|a| {
            let mut cost = d.cost(&a.cost);
            cost.conditions = a
                .condition
                .map(|c| d.static_cond(pool.condition(c)))
                .into_iter()
                .collect();
            crate::ast::AltCost {
                cost,
                count: a.count,
                others_gain: a.others_gain,
                cond_late: false,
                label: None,
            }
        }),
        flash_if: def.flash_if.map(|c| d.static_cond(pool.condition(c))),
        flash_if_may: false,
        flash_if_named: false,
        flash_if_long: false,
        flash_label: None,
        keywords_if: def
            .keywords_if
            .map(|(k, c)| (keywords(k), d.static_cond(pool.condition(c)))),
        keywords_if_label: None,
        cast_only_label: None,
        flash_cleanup: def.flash_cleanup,
        opponent_discard_enters: def.opponent_discard_enters,
        opponent_discard_counters: def.opponent_discard_counters,
        pronoun: None,
        self_noun: None,
        short_name: None,
        unkicked_targets: def.unkicked_targets.map(usize::from),
        kicked_drops: def.kicked_drops.map(usize::from),
        cast_only: def.cast_only.map(|c| d.static_cond(pool.condition(c))),
        cast_only_cant: false,
        kicker: def
            .kicker
            .as_deref()
            .filter(|_| def.kicker_cost.is_none())
            .cloned(),
        kicker2: def.kicker2.as_deref().cloned(),
        kicker_cost: def.kicker_cost.as_deref().map(|c| d.cost(c)),
        kicker_targets: def.kicker_targets,
        flashback: def
            .flashback
            .as_ref()
            .filter(|_| def.graveyard_cast.is_none())
            .map(|c| d.cost(c)),
        graveyard_alias: def.graveyard_alias.clone(),
        exile_cast: def.exile_cast,
        exile_cast_first: false,
        graveyard_cast: def.graveyard_cast.as_deref().map(|g| {
            let fb = def.flashback.as_deref().cloned().unwrap_or_default();
            let mut rest = fb.clone();
            rest.mana = antikythera_core::mana::ManaCost::default();
            crate::ast::GraveyardCast {
                cond: g
                    .condition
                    .filter(|_| !g.max_speed)
                    .map(|c| d.static_cond(pool.condition(c))),
                as_long_as: g.as_long_as,
                max_speed: g.max_speed,
                mana: g.alt_mana.then(|| fb.mana.clone()),
                extra: (!g.alt_mana && rest != CoreCost::default()).then(|| d.cost(&rest)),
                counter: g.counter,
                exile: g.exile,
                lead: false,
                more: def.grave_more,
            }
        }),
        groups: pool.filters().iter().map(|f| d.filter(f)).collect(),
        // Unleash's second static ability comes back with its keyword line.
        abilities: def
            .abilities
            .iter()
            .filter(|a| **a != crate::compile::unleash_static())
            // "When you do, exile that card." comes back with its "enters as
            // a copy" line.
            .filter(|a| {
                !matches!(a, antikythera_core::card::AbilityDef::Triggered(t)
                    if t.trigger == antikythera_core::card::TriggerSpec::Reflexive)
            })
            .map(|a| match a {
                // CR 702.172a: the single modes are the sets of one bit.
                antikythera_core::card::AbilityDef::Modal(modes) if !def.tiered.is_empty() => {
                    crate::ast::Ability::Tiered(d.tiered(&def.tiered, modes))
                }
                antikythera_core::card::AbilityDef::Modal(modes) if !def.spree.is_empty() => {
                    crate::ast::Ability::Spree(
                        def.spree
                            .iter()
                            .enumerate()
                            .filter_map(|(i, c)| {
                                modes.get((1 << i) - 1).map(|m| (c.clone(), d.mode(m)))
                            })
                            .collect(),
                    )
                }
                _ => d.ability(a),
            })
            .collect(),
        except: def.copy_except.as_ref().map(|x| Except {
            subtypes: x.subtypes.clone(),
            keywords: keywords(x.keywords),
            abilities: x.abilities.iter().map(|a| d.ability(a)).collect(),
            not_legendary: x.not_legendary,
            its_not: false,
            types: x.types.iter().collect(),
            pt: x.pt,
            colors: x.colors.iter().collect(),
            legendary: x.legendary,
            legendary_addition: false,
            creature_types: false,
            exactly: x.exactly,
            the_token: false,
            and_is: false,
            own_name: x.own_name,
            creature_noun: false,
            permanent_noun: false,
            token_noun: false,
            pt_apart: false,
            keywords_with: false,
            if_legendary: false,
        }),
        except_alt: None,
        mismatch: None,
        line: 0,
    }
}

struct Decompiler<'a> {
    pool: &'a CardPool,
}

impl Decompiler<'_> {
    /// A characteristic-defining ability's count (`Modification::CdaPt`):
    /// the counts a static ability can judge (`layers::per_count`); others
    /// read as domain.
    fn cda_count(&self, c: &antikythera_core::card::CountExpr) -> crate::ast::CountExpr {
        use crate::ast::CountExpr as A;
        use antikythera_core::card::CountExpr as C;
        match c {
            C::Permanents(f) => A::Permanents(self.filter(f)),
            C::Life => A::Life,
            C::Speed => A::Speed,
            C::ThoseStillExiled => A::ThoseStillExiled,
            C::CardsInHand => A::CardsInHand,
            C::CardsInGraveyard(f) => A::CardsInGraveyard(f.as_ref().map(|f| self.filter(f))),
            C::CardsInAllGraveyards(f) => A::CardsInGraveyards {
                filter: f.as_ref().map(|f| self.filter(f)),
                each: false,
            },
            C::CardTypesInAllGraveyards => A::CardTypesInGraveyards,
            C::DiscoveredMv => A::DiscoveredMv,
            C::CounteredThisWay => A::CounteredThisWay,
            C::CardTypesInGraveyard => A::CardTypesInGraveyard,
            C::Plus(n, inner) => A::Plus {
                n: *n,
                word: false,
                after: false,
                inner: Box::new(self.cda_count(inner)),
            },
            C::Times(n, inner) => A::Times(*n, Box::new(self.cda_count(inner))),
            C::Divided { by, up, inner } => A::Divided {
                by: *by,
                up: *up,
                inner: Box::new(self.cda_count(inner)),
            },
            C::Sum(a, b) => A::Sum(Box::new(self.cda_count(a)), Box::new(self.cda_count(b))),
            C::ColorsAmongPermanents => A::ColorsAmongPermanents,
            C::ColorsAmong(f) => A::ColorsAmong(self.filter(f)),
            C::CardTypesAmong(f) => A::CardTypesAmong(self.filter(f)),
            C::CreatureTypesAmong(f) => A::CreatureTypesAmong(self.filter(f)),
            C::PlaneswalkerTypesAmong(f) => A::PlaneswalkerTypesAmong(self.filter(f)),
            C::ColorPairsAmong(f) => A::ColorPairsAmong(self.filter(f)),
            C::OpponentsControlling(f) => A::OpponentsControlling(self.filter(f)),
            C::TheirPermanents(f) => A::TheirPermanents(self.filter(f)),
            C::ChosenHand { their } => A::ChosenHand { their: *their },
            C::UnlockedDoors => A::UnlockedDoors,
            C::ItsCreatureTypes(n) => A::ItsCreatureTypes(*n),
            C::Prime(c) => A::Prime(Box::new(self.cda_count(c))),
            C::PermanentTypesInGraveyard => A::PermanentTypesInGraveyard,
            C::GraveyardsWithAtLeast(n) => A::GraveyardsWithAtLeast(*n),
            C::CountersAmong(k, f) => A::CountersAmong(*k, self.filter(f)),
            C::CounterKindsAmong(f) => A::CounterKindsAmong(self.filter(f)),
            C::SharingCreatureType(f) => A::SharingCreatureType(self.filter(f)),
            C::Happened(t) if *t == TurnCount::of(TurnEvent::Drew, TurnWho::You) => {
                A::CardsDrawnThisTurn
            }
            C::ModesChosen => A::ModesChosen,
            C::TimesResolved => A::TimesResolved,
            C::ThatSpellSymbols(cs) if cs.iter().count() == 1 => {
                A::ThatSpellSymbols(cs.iter().next().expect("one color"))
            }
            _ => A::Domain,
        }
    }

    /// What restricted mana may be spent on (CR 106.6).
    fn mana_restriction(
        &self,
        r: &antikythera_core::card::ManaRestriction,
    ) -> crate::ast::ManaRestriction {
        crate::ast::ManaRestriction {
            spells: r.spells.as_ref().map(|f| self.filter(f)),
            abilities: r.abilities,
            ability_source: r.ability_source.as_ref().map(|f| self.filter(f)),
            foretell: r.foretell,
            disturb: r.disturb,
            wording: r.wording,
            plural: r.plural,
            bare: r.bare,
            ways: r.ways,
            x_spells: r.x_spells.as_ref().map(|f| Box::new(self.filter(f))),
        }
    }

    #[allow(clippy::too_many_lines)] // one field per line
    fn filter(&self, f: &ObjFilter) -> Filter {
        Filter {
            who: f.who,
            types: types(f.types),
            not_types: types(f.not_types),
            supertypes: supertypes(f.supertypes),
            not_supertypes: supertypes(f.not_supertypes),
            colors: f.colors.map(colors),
            not_colors: colors(f.not_colors),
            keywords: keywords(f.keywords),
            not_keywords: keywords(f.not_keywords),
            all: false,
            subtypes: f
                .subtypes
                .iter()
                .map(|s| self.pool.subtype_name(*s).to_string())
                .collect(),
            not_subtypes: f
                .not_subtypes
                .iter()
                .map(|s| self.pool.subtype_name(*s).to_string())
                .collect(),
            relation: f.relation,
            enchanted: f.enchanted,
            chosen_linked: f.chosen_linked,
            enchanted_permanent: false,
            paired: f.paired.then_some(false),
            no_abilities: f.no_abilities,
            dont_control: false,
            your_opponents: false,
            they_control: false,
            per_opponent: false,
            per_player: false,
            defending: false,
            any_types: types(f.any_types),
            spell_each: false,
            power: f.power,
            toughness: f.toughness,
            mana_value: f.mana_value,
            color_count: f.color_count,
            tapped: f.tapped,
            attacking: f.attacking,
            blocking: f.blocking,
            damaged: f.damaged,
            damaged_short: false,
            entered_long: false,
            put_there_anywhere: false,
            each: false,
            enters_under: false,
            enters_tapped: false,
            status: f.status,
            counter_many: false,
            counter_some: false,
            counter_without: 0,
            cycling_ability: false,
            chosen: (f.chosen && f.status.equal_chosen.is_none())
                .then_some(crate::ast::OfChosen::ChosenType),
            same: f.same.map(|r| {
                use crate::ast::SameRef;
                use antikythera_core::card::{SameOf, SameWhat};
                match (r.of, r.what) {
                    (SameOf::Source, SameWhat::NotName) => SameRef::NotNamedThis,
                    (SameOf::Source, SameWhat::LesserPower) => SameRef::LesserPower,
                    (SameOf::Source, SameWhat::GreaterPower) => SameRef::GreaterPower,
                    (SameOf::Source, SameWhat::Color) => SameRef::ItsColors,
                    (SameOf::Exiled(a), SameWhat::Name) => SameRef::ExiledName(a),
                    (SameOf::Exiled(a), SameWhat::Color) => SameRef::ExiledColor(a),
                    (SameOf::Exiled(a), _) => SameRef::ExiledType(a),
                    (SameOf::Triggering, SameWhat::LesserManaValue) => SameRef::LesserManaValue,
                    (SameOf::Triggering, SameWhat::Name) => SameRef::TriggeringName,
                    (SameOf::Triggering, SameWhat::TotalPowerToughness) => {
                        SameRef::TriggeringTotalPt
                    }
                    (SameOf::Triggering, _) => SameRef::NotTriggering,
                    (SameOf::Source, SameWhat::ManaValueAtMostPower) => {
                        SameRef::ManaValueAtMostPower
                    }
                    (SameOf::Source, _) => SameRef::NamedThis,
                    (SameOf::Target(n), SameWhat::Color) => {
                        SameRef::SharesColorWith(usize::from(n))
                    }
                    (SameOf::Target(_), SameWhat::SharesType) => SameRef::ShareCardType,
                    (SameOf::Target(_), SameWhat::SharesPermanentType) => {
                        SameRef::SharePermanentType
                    }
                    (SameOf::Target(_), SameWhat::SharesCreatureType) => SameRef::ShareCreatureType,
                    (SameOf::Target(_), SameWhat::DifferentController) => {
                        SameRef::DifferentControllers
                    }
                    (SameOf::Target(_), SameWhat::SameController)
                        if f.who == Some(antikythera_core::card::Who::Opponents) =>
                    {
                        SameRef::SameOpponent
                    }
                    (SameOf::Target(_), SameWhat::SameController) => SameRef::SameController,
                    (SameOf::Target(n), _) => SameRef::SameNameAs(usize::from(n)),
                }
            }),
            named_card: f.named.map(|(d, _)| self.pool.get(d).name.clone()),
            named_first: false,
            enchanted_late: false,
            equipped_late: false,
            attacking_late: false,
            attached_to: f.attached_to.map(|a| {
                use crate::ast::AttachedRef;
                use antikythera_core::card::AttachedTo;
                match a {
                    AttachedTo::Source => AttachedRef::Source,
                    AttachedTo::SourceHost => AttachedRef::Host,
                    AttachedTo::TriggeringObject => AttachedRef::TriggeringObject,
                    AttachedTo::Controller => AttachedRef::You,
                    AttachedTo::Target(n) => AttachedRef::Target(usize::from(n)),
                }
            }),
            combat_with: f.combat_with.map(|w| {
                use crate::ast::CombatRef;
                use antikythera_core::card::CombatWith;
                match w {
                    CombatWith::Blocking => CombatRef::BlockingThis,
                    CombatWith::BlockedBy => CombatRef::BlockedByThis,
                    CombatWith::BlockingOrBlockedBy => CombatRef::BlockingOrBlockedByThis,
                    CombatWith::Crewed => CombatRef::CrewedIt,
                    CombatWith::Saddled => CombatRef::SaddledIt,
                    CombatWith::CrewedBy => CombatRef::CrewedByThis,
                }
            }),
            that_player: f.that_player,
            attached_sub: f
                .status
                .attached_sub
                .map(|s| self.pool.subtype_name(s).to_string()),
            that_opponent: false,
            their: false,
            in_zone: false,
            not_attached: f.not_attached,
            enchanted_player: f.enchanted_player,
            other_than_this: false,
            not_granter: f.not_granter,
            name_unlike: f.name_unlike.as_ref().map(|g| Box::new(self.filter(g))),
            name_like: f.name_like.as_ref().map(|g| Box::new(self.filter(g))),
            name_like_has: false,

            basic_land_type: false,
            greatest_per_player: false,
            greatest_on_battlefield: false,
            creature_controller: false,
            unchosen_wording: crate::ast::UnchosenWording::Other,
            and_you: false,
            and_this: false,
            and_or: false,
            and_list: false,
            or_list: false,
            that_are: false,
            all_word: false,
            exiled_it: false,
            those: false,
            article: false,
            control_late: false,
            pt_word: false,
            subtype_neg_first: false,
            isnt_subtypes: false,
            except_for: false,
            other_than_list: false,
            chosen_early: false,
            control_early: false,
            face_up: false,
            neg_before_color: false,
            plural: false,
            or: f.or.as_ref().map(|a| Box::new(self.filter(a))),
            alt_article: false,
            alt_card: false,
            targeting: f.targeting.as_ref().map(|t| {
                Box::new(crate::ast::Targeting {
                    you: t.you,
                    player: t.player,
                    filter: t.filter.as_ref().map(|g| self.filter(g)),
                    opponent: t.opponent,
                    single: t.single,
                    one_or_more: false,
                    if_has: false,
                })
            }),
        }
    }

    fn target(&self, t: TargetSpec) -> Target {
        match t {
            TargetSpec::CreatureWithSubtype(s) => {
                Target::CreatureOfSubtype(self.pool.subtype_name(s).to_string())
            }
            TargetSpec::Filtered(i) => Target::Filter(self.filter(self.pool.filter(i))),
            TargetSpec::SpellFiltered(i) => Target::Spell(self.filter(self.pool.filter(i))),
            TargetSpec::SpellOr(i) => Target::SpellOr(self.filter(self.pool.filter(i))),
            TargetSpec::PermanentOrSuspended(i) => {
                Target::PermanentOrSuspended(self.filter(self.pool.filter(i)))
            }
            TargetSpec::PermanentOrGraveyard(i) => {
                Target::PermanentOrGraveyard(self.filter(self.pool.filter(i)))
            }
            TargetSpec::GraveyardOrExile { grave, exile } => Target::GraveyardOrExile {
                grave: self.filter(self.pool.filter(grave)),
                exile: self.filter(self.pool.filter(exile)),
            },
            TargetSpec::GraveyardCard {
                filter,
                who,
                graveyards,
            } => Target::GraveyardCard {
                filter: self.filter(self.pool.filter(filter)),
                who,
                graveyards,
            },
            TargetSpec::ExileCard {
                filter,
                who,
                linked,
            } => Target::ExileCard {
                filter: self.filter(self.pool.filter(filter)),
                who,
                linked,
            },
            TargetSpec::UpTo(_) => Target::UpTo(Box::new(self.target(self.pool.base_spec(t)))),
            TargetSpec::Random(_) => Target::Random(Box::new(self.target(self.pool.base_spec(t)))),
            TargetSpec::Many(i) => {
                let m = self.pool.many(i);
                Target::Many {
                    target: Box::new(self.target(m.spec)),
                    min: m.min,
                    max: if m.each_card_type || m.each_color {
                        Some(antikythera_core::card::Num::N(1))
                    } else {
                        m.max
                    },
                    total: m.total_mv,
                    different: m.different_names,
                    each_type: m.each_card_type,
                    each_color: m.each_color,
                }
            }
            other => Target::Spec(other),
        }
    }

    /// Tiered (CR 702.183): each mode with its cost.
    fn tiered(
        &self,
        costs: &[antikythera_core::mana::ManaCost],
        modes: &[antikythera_core::card::Mode],
    ) -> Vec<(antikythera_core::mana::ManaCost, Mode)> {
        costs
            .iter()
            .zip(modes)
            .map(|(c, m)| (c.clone(), self.mode(m)))
            .collect()
    }

    fn mode(&self, m: &antikythera_core::card::Mode) -> Mode {
        Mode {
            targets: m.targets.iter().map(|t| self.target(*t)).collect(),
            effects: self.sentences(&m.effects),
            name: m.name.clone(),
        }
    }

    /// "Choose two": only pairs; the first ones, (0, 1), (0, 2), ...,
    /// give every single mode. `None` for other modes.
    fn modal_two(&self, modes: &[antikythera_core::card::Mode]) -> Option<Vec<Mode>> {
        if modes.is_empty() || !modes.iter().all(|m| m.split.is_some()) {
            return None;
        }
        let n = (2..=modes.len() + 1)
            .find(|n| n * (n - 1) / 2 == modes.len())
            .unwrap_or(2);
        let mut singles = Vec::new();
        for (i, m) in modes.iter().take(n - 1).enumerate() {
            let (e, t) = m
                .split
                .map_or((0, 0), |(e, t)| (usize::from(e), usize::from(t)));
            if i == 0 {
                singles.push(self.mode_part(m, ..e, ..t));
            }
            singles.push(self.mode_part(m, e.., t..));
        }
        Some(singles)
    }

    /// One mode of a "choose two" pair: some of its effects and targets.
    fn mode_part<E, T>(&self, m: &antikythera_core::card::Mode, effects: E, targets: T) -> Mode
    where
        E: std::slice::SliceIndex<[CoreEffect], Output = [CoreEffect]>,
        T: std::slice::SliceIndex<[TargetSpec], Output = [TargetSpec]>,
    {
        Mode {
            targets: m.targets[targets].iter().map(|t| self.target(*t)).collect(),
            effects: self.sentences(&m.effects[effects]),
            name: None,
        }
    }

    /// A cost's graveyard exile: `exile 2 cards from graveyard`, or
    /// `exile any number black cards from graveyard with 15 symbols`
    /// (`Cost::exile_pips`).
    fn exile_cards(&self, c: &CoreCost) -> Option<Box<crate::ast::ExileCards>> {
        if let Some((color, k)) = c.exile_pips {
            return Some(Box::new(crate::ast::ExileCards {
                n: 0,
                x: false,
                filter: Some(crate::ast::Filter {
                    colors: Some(vec![color]),
                    ..crate::ast::Filter::default()
                }),
                top: false,
                pips: Some(k),
            }));
        }
        c.exile_cards.as_ref().map(|g| {
            Box::new(crate::ast::ExileCards {
                n: g.n,
                x: g.x,
                filter: g.filter.as_ref().map(|f| self.filter(f)),
                top: g.top,
                pips: None,
            })
        })
    }

    fn cost(&self, c: &CoreCost) -> Cost {
        Cost {
            mana: c.mana.clone(),
            x_not_zero: c.x_not_zero,
            uncopyable: c.uncopyable,
            discard_self: c.discard_self,
            per_turn: 0,
            keyword: None,
            tap: c.tap,
            life: c.life,
            discard: c.discard,
            discard_x: c.discard_x,
            discard_random: c.discard_random,
            discard_filter: c.discard_filter.as_ref().map(|f| self.filter(f)),
            discard_exile: c.discard_exile,
            loyalty: (c.loyalty != 0 || c.loyalty_x || c.loyalty_ability).then_some(c.loyalty),
            loyalty_x: c.loyalty_x,
            sacrifice: match (&c.sacrifice, c.sac_also.as_deref().map(Vec::as_slice)) {
                // "Sacrifice a Swamp and a Forest": the first filter leads.
                (None, Some([f, ..])) => Some(SacCost::Filter(self.filter(f))),
                (s, _) => s.as_ref().map(|s| match s {
                    CoreSacCost::This => SacCost::This,
                    CoreSacCost::Granter => SacCost::Granter,
                    CoreSacCost::Filter(f) => SacCost::Filter(self.filter(f)),
                }),
            },
            mill: c.mill,
            exile_top: c.exile_top,
            hand_to_top: c.hand_to_top,
            bottom_this: c.bottom_this,
            sac_also: match (&c.sacrifice, c.sac_also.as_deref().map(Vec::as_slice)) {
                (None, Some([_, rest @ ..])) => rest.iter().map(|f| self.filter(f)).collect(),
                (_, Some(fs)) => fs.iter().map(|f| self.filter(f)).collect(),
                _ => Vec::new(),
            },
            sac_also_part: matches!(c.sacrifice, Some(CoreSacCost::Filter(_)))
                && c.sac_also.is_some(),
            sorcery: false,
            from_graveyard: false,
            from_exile: false,
            exile_self: c.exile_self,
            bottom_self: c.bottom_self,
            exile_hand: c.exile_hand,
            exile_this: c.exile_this,
            exile_this_joined: false,
            exile_self_joined: false,
            crew: c.crew,
            remove_counters: c.remove_counters,
            put_counters: c.put_counters,
            energy: c.energy,
            blight: c.blight,
            evidence: c.evidence,
            forage: c.forage,
            waterbend: c.waterbend,
            convoke: c.convoke,
            exert: c.exert,
            discard_hand: c.discard_hand,
            life_x: c.life_x,
            half_life: c.half_life,
            blight_put: c.blight_put,
            blight_x: c.blight_x,
            process: c.process,
            remove_from_creature: c.remove_from_creature,
            remove_among: c.remove_among.as_deref().map(|f| self.filter(f)),
            remove_from_one: false,
            sacrifice_any: c.sacrifice_any,
            remove_x: c.remove_x && !c.remove_all,
            remove_all: c.remove_all,
            different_names: c.different_names,
            remove_any: false,
            remove_one_or_more: false,
            untap: c.untap,
            chosen: c.chosen,
            count: c.count,
            exile_cards: self.exile_cards(c),
            order: Vec::new(),
            conditions: Vec::new(),
            once_ever: false,
            activators: None,
            restrict: Vec::new(),
            reduce: None,
            reveal_hand: c.reveal_hand,
            reveal_this: c.reveal_self,
            behold: c.behold.as_ref().map(|b| {
                Box::new(crate::ast::Behold {
                    filter: self.filter(&b.filter),
                    n: b.n,
                    exile: b.exile,
                    optional: false,
                    reveal: b.hand,
                    x: b.x,
                    in_hand: false,
                    choose: b.strongest,
                    warped: b.warped,
                })
            }),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per condition
    fn static_cond(&self, c: &StaticCondition) -> StaticCond {
        let unowned = |f: &ObjFilter| {
            let mut f = self.filter(f);
            f.set_who(None);
            f
        };
        match c {
            StaticCondition::CardsInGraveyard(n) => StaticCond::CardsInGraveyard(*n),
            StaticCondition::CardsInExile(n) => StaticCond::CardsInExile(*n),
            StaticCondition::TopCard(f) => StaticCond::TopCard(self.filter(f)),
            StaticCondition::CountAtLeast(c, n) => {
                StaticCond::CountAtLeast(Box::new(self.cda_count(c)), *n)
            }
            StaticCondition::CountAtLeastLibrary(c) => {
                StaticCond::XWhereAtLeastLibrary(Box::new(self.cda_count(c)))
            }
            StaticCondition::CardTypesInGraveyard(n) => StaticCond::CardTypesInGraveyard(*n),
            StaticCondition::YouControl { filter, at_least } => StaticCond::YouControl {
                filter: unowned(filter),
                at_least: *at_least,
            },
            StaticCondition::YourTurn => StaticCond::YourTurn,
            StaticCondition::NotYourTurn => StaticCond::NotYourTurn,
            StaticCondition::NotTheirTurn => StaticCond::NotTheirTurn,
            StaticCondition::ThatLostLife => StaticCond::TheyLostLife,
            StaticCondition::WonClash => StaticCond::WonClash,
            StaticCondition::TriggerAttachedTo(f) => StaticCond::ItAttachedTo(unowned(f)),
            StaticCondition::YouControlGreaterMv { filter, target } => {
                StaticCond::YouControlGreaterMv {
                    filter: unowned(filter),
                    target: usize::from(*target),
                }
            }
            StaticCondition::DefenderMostLife => {
                unreachable!("only a trigger's condition (`TrigCond::DefenderMostLife`)")
            }
            StaticCondition::ThatLife { n, cmp } => StaticCond::TargetLife {
                n: 0,
                life: *n,
                cmp: *cmp,
            },
            StaticCondition::Attacking { filter, you } => StaticCond::AttackerIs {
                filter: self.filter(filter),
                you: *you,
            },
            StaticCondition::AsCast(inner) => match &**inner {
                StaticCondition::YouControl { filter, .. } => {
                    StaticCond::ControlledAsCast(self.filter(filter))
                }
                StaticCondition::Happened { n, .. } => StaticCond::CastAsNth(n + 1),
                _ => StaticCond::CastDuringMain,
            },
            StaticCondition::SourceAttacking => StaticCond::Attacking,
            StaticCondition::SourceEnchanted => StaticCond::Enchanted,
            StaticCondition::SourceEquipped => StaticCond::Equipped,
            StaticCondition::SourceMonstrous => StaticCond::Monstrous,
            StaticCondition::SourceRenowned => StaticCond::Renowned,
            StaticCondition::SourceSuspected(b) => StaticCond::Suspected(*b),
            StaticCondition::OpponentLifeAtMost(n) => StaticCond::OpponentLifeAtMost(*n),
            StaticCondition::UnspentMana(n) => StaticCond::UnspentMana(*n),
            StaticCondition::MoreLifeThanOpponent => StaticCond::MoreLifeThanOpponent,
            StaticCondition::BasicLandTypes(n) => StaticCond::BasicLandTypes(*n),
            StaticCondition::LifeVsStarting { at_least, below } => StaticCond::LifeVsStarting {
                at_least: *at_least,
                below: *below,
                wording: if *below {
                    4
                } else if *at_least == 1 {
                    0
                } else if *at_least == 0 {
                    1
                } else {
                    3
                },
            },
            StaticCondition::YourLife { n, at_least } => StaticCond::YourLife {
                n: *n,
                at_least: *at_least,
                total: false,
            },
            StaticCondition::AnyPlayerLifeAtMost(n) => StaticCond::AnyPlayerLifeAtMost(*n),
            StaticCondition::YourLifeExactly(n) => StaticCond::YourLifeExactly(*n),
            StaticCondition::LifeAtMostHalfStarting => StaticCond::LifeAtMostHalfStarting,
            StaticCondition::OpponentPoisonAtLeast(n) => StaticCond::OpponentPoisonAtLeast(*n),
            StaticCondition::SourceCounterParity { even } => StaticCond::SourceCounterParity(*even),
            StaticCondition::SourceCounters { kind, n, at_least } => StaticCond::SourceCounters {
                kind: *kind,
                n: *n,
                at_least: *at_least,
            },
            StaticCondition::DefenderControls { filter, at_least } => {
                StaticCond::DefenderControls {
                    filter: unowned(filter),
                    at_least: *at_least,
                }
            }
            StaticCondition::YouControlNone(f)
                if f.who == Some(antikythera_core::card::Who::Opponents) =>
            {
                StaticCond::OpponentsControlNone(unowned(f))
            }
            StaticCondition::YouControlNone(f) => StaticCond::YouControlNone(unowned(f)),
            StaticCondition::PlayerControlsNone(f) => StaticCond::PlayerControlsNone(unowned(f)),
            StaticCondition::YouControlAtMost { filter, n } => StaticCond::YouControlAtMost {
                filter: unowned(filter),
                n: *n,
            },
            StaticCondition::YouControlEach(fs) => {
                StaticCond::YouControlEach(fs.iter().map(&unowned).collect())
            }
            StaticCondition::OnBattlefield { filter, at_least } => StaticCond::OnBattlefield {
                filter: self.filter(filter),
                at_least: *at_least,
            },
            StaticCondition::DefenderPoisoned => StaticCond::DefenderPoisoned,
            StaticCondition::OthersInCombat {
                filter,
                at_least,
                also,
                block,
            } => StaticCond::OthersInCombat {
                filter: self.filter(filter),
                at_least: *at_least,
                also: *also,
                block: *block,
            },
            StaticCondition::MoreCreaturesThanOpponent { attacking } => {
                StaticCond::MoreCreaturesThanOpponent {
                    attacking: *attacking,
                }
            }
            StaticCondition::UnlockedDoors(n) => StaticCond::UnlockedDoors(*n),
            StaticCondition::UnlockedDoorNames(n) => StaticCond::UnlockedDoorNames(*n),
            StaticCondition::SourceAttackedBattle => StaticCond::AttackedBattleThisTurn,
            StaticCondition::AttackedLastTurn => StaticCond::AttackedLastTurn,
            StaticCondition::ProwlDamage(_) => unreachable!("only prowl's alternative cost"),
            // An impulse permission's "if it's an instant or sorcery spell"
            // (a trigger's condition is `TrigCond::ItsStat`).
            StaticCondition::TriggerIs(f)
                if *f
                    == antikythera_core::card::ObjFilter {
                        same: Some(antikythera_core::card::Same {
                            of: antikythera_core::card::SameOf::Source,
                            what: antikythera_core::card::SameWhat::GreaterPower,
                        }),
                        ..antikythera_core::card::ObjFilter::default()
                    } =>
            {
                StaticCond::TriggerPowerGreater
            }
            StaticCondition::TriggerIs(f) => StaticCond::CardIs(unowned(f)),
            StaticCondition::Escaped => StaticCond::Escaped,
            StaticCondition::Kicked => StaticCond::Kicked,
            StaticCondition::Bargained => StaticCond::Bargained,
            StaticCondition::Teamwork => StaticCond::Teamwork,
            StaticCondition::Beheld => StaticCond::Beheld,
            StaticCondition::NoManaSpent => StaticCond::NoManaSpent,
            StaticCondition::XIs { n, at_least } => StaticCond::XIs {
                n: *n,
                at_least: *at_least,
            },
            StaticCondition::NotKicked => StaticCond::NotKicked,
            StaticCondition::ThatKicked => StaticCond::ThatKicked,
            StaticCondition::Impending => StaticCond::Impending,
            c if *c == crate::compile::all_four_bent() => StaticCond::AllFourBent,
            StaticCondition::And(a, b)
                if **a == StaticCondition::ThatIsOpponent
                    && matches!(
                        **b,
                        StaticCondition::PlayerHand {
                            who: antikythera_core::card::HandPlayer::That,
                            at_most: false,
                            ..
                        }
                    ) =>
            {
                let StaticCondition::PlayerHand { n, .. } = **b else {
                    unreachable!("matched above")
                };
                StaticCond::ThatOpponentHand(n)
            }
            StaticCondition::And(a, b)
                if **a == StaticCondition::happened(TurnEvent::LifeLost, TurnWho::You)
                    && **b == StaticCondition::happened(TurnEvent::LifeGained, TurnWho::You) =>
            {
                StaticCond::LostLifeThisTurn { gained: true }
            }
            // "If {U}{B} was spent to cast this spell".
            StaticCondition::And(a, b)
                if matches!(
                    (&**a, &**b),
                    (
                        StaticCondition::ManaSpent {
                            kind: antikythera_core::card::SpentKind::Color(_),
                            at_least: 1,
                            that: false,
                        },
                        StaticCondition::ManaSpent {
                            kind: antikythera_core::card::SpentKind::Color(_),
                            at_least: 1,
                            that: false,
                        },
                    )
                ) =>
            {
                let color = |c: &StaticCondition| match c {
                    StaticCondition::ManaSpent {
                        kind: antikythera_core::card::SpentKind::Color(c),
                        ..
                    } => *c,
                    _ => unreachable!("matched above"),
                };
                StaticCond::SpentBoth(color(a), color(b))
            }
            StaticCondition::And(a, b) => {
                match (self.static_cond(a), self.static_cond(b)) {
                    // "a Pirate and a Vehicle attacked this combat".
                    (
                        StaticCond::AttackedThisCombat(mut first),
                        StaticCond::AttackedThisCombat(second),
                    ) => {
                        first.extend(second);
                        StaticCond::AttackedThisCombat(first)
                    }
                    (left, right) => StaticCond::And(Box::new(left), Box::new(right)),
                }
            }
            StaticCondition::OpponentMoreLands => StaticCond::OpponentMoreLands,
            StaticCondition::OpponentHasMore(w) => StaticCond::OpponentHasMore(*w),
            StaticCondition::PlayerHand { who, n, at_most } => StaticCond::PlayerHand {
                who: *who,
                n: *n,
                at_most: *at_most,
            },
            StaticCondition::PlayerMoreHand(w) => StaticCond::PlayerMoreHand(*w),
            StaticCondition::ThatFewerLands => StaticCond::ThatFewerLands,
            StaticCondition::EachGreatestPowerYours => StaticCond::EachGreatestPowerYours,
            StaticCondition::TriggerHadYourAura => StaticCond::TriggerHadYourAura,
            StaticCondition::TargetControllerNoOtherCreatures => {
                StaticCond::TargetControllerNoOtherCreatures
            }
            StaticCondition::ThatIsOpponent => {
                unreachable!("only with a hand size (`StaticCond::ThatOpponentHand`)")
            }
            StaticCondition::ThatCompared { what, you_more } => StaticCond::ThatCompared {
                what: *what,
                you_more: *you_more,
            },
            StaticCondition::LibraryEmpty => StaticCond::LibraryEmpty,
            StaticCondition::NotYourMainPhase => StaticCond::NotYourMainPhase,
            StaticCondition::NotCastFrom(_) => StaticCond::NotCastFromHand,
            StaticCondition::WasCast => StaticCond::WasCast,
            StaticCondition::FirstSpellThisGame => StaticCond::FirstSpellThisGame,
            StaticCondition::CameFrom { zone, wording } => StaticCond::CameFrom {
                zone: *zone,
                wording: *wording,
            },
            StaticCondition::TotalToughness(n) => StaticCond::TotalToughness(*n),
            StaticCondition::SneakPaid(p) => StaticCond::SneakPaid(*p),
            StaticCondition::SneakPaidThisTurn(p) => StaticCond::SneakPaidThisTurn(*p),
            StaticCondition::MayhemPaid => StaticCond::MayhemPaid,
            StaticCondition::ProwlPaid => StaticCond::ProwlPaid,
            StaticCondition::KickedWith(i) => StaticCond::KickedWith(*i),
            StaticCondition::ThatNoneSpent { colored, that } => StaticCond::ThatNoneSpent {
                colored: *colored,
                that: *that,
            },
            StaticCondition::AltPaid { kind, this } => StaticCond::AltPaid {
                kind: *kind,
                this: *this,
            },
            StaticCondition::MoreVotes { .. } => unreachable!("a vote's words are the card's"),
            StaticCondition::WebSlung(p) => StaticCond::WebSlung(*p),
            StaticCondition::OptionalCostPaid => StaticCond::EvidenceCollected,
            StaticCondition::OffspringPaid => unreachable!("only offspring's trigger"),
            StaticCondition::Chose(_) => unreachable!("only a named option's ability"),
            StaticCondition::Saddled => StaticCond::Saddled,
            StaticCondition::GraveyardCards { filter, at_least } => StaticCond::GraveyardCards {
                filter: unowned(filter),
                at_least: *at_least,
                wording: crate::ast::GraveyardWording::ThereAre,
            },
            // Only "flash if you pay {2} more" negates sorcery timing.
            StaticCondition::Not(a) if **a == StaticCondition::SorceryTiming => {
                StaticCond::FlashPay(2)
            }
            StaticCondition::SorceryTiming => StaticCond::Not(Box::new(StaticCond::FlashPay(2))),
            StaticCondition::Not(a)
                if matches!(
                    **a,
                    StaticCondition::CastFrom(antikythera_core::state::Zone::Hand)
                ) =>
            {
                StaticCond::WasntCastFromHand
            }
            StaticCondition::Not(a) => match &**a {
                StaticCondition::CountAtLeast(c, n) => {
                    StaticCond::CountBelow(Box::new(self.cda_count(c)), *n)
                }
                StaticCondition::SourceHistory(what) => StaticCond::SourceHistory {
                    what: *what,
                    not: true,
                },
                StaticCondition::Saddled => StaticCond::NotSaddled,
                _ => StaticCond::Not(Box::new(self.static_cond(a))),
            },
            StaticCondition::SharedCreatureType(n) => StaticCond::SharedCreatureType(*n),
            StaticCondition::ThatPlayer(c) => StaticCond::ThatPlayer {
                cond: Box::new(self.static_cond(c)),
                they: false,
            },
            StaticCondition::Or(a, b)
                if **a == StaticCondition::happened(TurnEvent::Scried, TurnWho::You)
                    && **b == StaticCondition::happened(TurnEvent::Surveilled, TurnWho::You) =>
            {
                StaticCond::ScriedOrSurveilledThisTurn
            }
            StaticCondition::Or(a, b)
                if **a == StaticCondition::happened(TurnEvent::NonlandLeft, TurnWho::Anyone)
                    && **b == StaticCondition::happened(TurnEvent::Warped, TurnWho::Anyone) =>
            {
                StaticCond::Void
            }
            StaticCondition::Or(a, b)
                if **a == StaticCondition::happened(TurnEvent::LifeGained, TurnWho::You)
                    && **b == StaticCondition::happened(TurnEvent::LifeLost, TurnWho::You) =>
            {
                StaticCond::GainedLifeThisTurn { or_lost: true }
            }
            StaticCondition::Or(a, b)
                if **a == StaticCondition::happened(TurnEvent::Discarded, TurnWho::You)
                    && **b
                        == StaticCondition::happened(TurnEvent::Discarded, TurnWho::Opponent) =>
            {
                StaticCond::PlayerDiscardedThisTurn
            }
            // "a player lost 4 or more life this turn": you or an opponent.
            StaticCondition::Or(a, b)
                if matches!(
                    (&**a, &**b),
                    (
                        StaticCondition::Happened { count: x, cmp: antikythera_core::card::Cmp::AtLeast, n: m },
                        StaticCondition::Happened { count: y, cmp: antikythera_core::card::Cmp::AtLeast, n: k },
                    ) if *x == TurnCount::of(TurnEvent::LifeLost, TurnWho::You)
                        && *y == TurnCount::of(TurnEvent::LifeLost, TurnWho::Opponent)
                        && m == k
                ) =>
            {
                let StaticCondition::Happened { n, .. } = &**a else {
                    unreachable!()
                };
                StaticCond::LifeLostAtLeast {
                    who: TurnWho::Anyone,
                    n: *n,
                }
            }
            // "a player was dealt 6 or more combat damage this turn": you
            // or an opponent.
            StaticCondition::Or(a, b)
                if matches!(
                    (&**a, &**b),
                    (
                        StaticCondition::Happened { count: x, cmp: antikythera_core::card::Cmp::AtLeast, n: m },
                        StaticCondition::Happened { count: y, cmp: antikythera_core::card::Cmp::AtLeast, n: k },
                    ) if *x == TurnCount::of(TurnEvent::CombatDamageTaken, TurnWho::You)
                        && *y == TurnCount::of(TurnEvent::CombatDamageTaken, TurnWho::Opponent)
                        && m == k
                ) =>
            {
                let StaticCondition::Happened { n, .. } = &**a else {
                    unreachable!()
                };
                StaticCond::PlayerCombatDamageThisTurn(*n)
            }
            StaticCondition::Or(a, b) => {
                StaticCond::Or(Box::new(self.static_cond(a)), Box::new(self.static_cond(b)))
            }
            StaticCondition::OpponentGraveyard(n) => StaticCond::OpponentGraveyard(*n),
            StaticCondition::DefenderGraveyard(n) => StaticCond::DefenderGraveyard(*n),
            StaticCondition::ManaValuesInGraveyard(n) => StaticCond::ManaValuesInGraveyard(*n),
            StaticCondition::OpponentControls { filter, at_least } => {
                StaticCond::OpponentControls {
                    filter: unowned(filter),
                    at_least: *at_least,
                }
            }
            StaticCondition::SourceOnBattlefield => StaticCond::StillOnBattlefield,
            StaticCondition::ItEnteredUnderYourControl => StaticCond::EnteredUnderYourControl,
            StaticCondition::SourceIs(f) => StaticCond::Is(unowned(f)),
            StaticCondition::SourceModified => StaticCond::Modified,
            StaticCondition::SourceAttackingAlone => StaticCond::AttackingAlone,
            StaticCondition::SourceAttackedOrBlocked => StaticCond::AttackedOrBlocked,
            StaticCondition::AttackedTotalPower(n) => StaticCond::AttackedTotalPower(*n),
            StaticCondition::SourceBlocked => StaticCond::Blocked,
            StaticCondition::SourceBeingBlocked => StaticCond::BeingBlocked,
            StaticCondition::AttachedIs(f) => StaticCond::AttachedIs(unowned(f)),
            StaticCondition::AttachedInCombatWith(f) => {
                StaticCond::AttachedInCombatWith(unowned(f))
            }
            StaticCondition::CastFrom(z) => StaticCond::CastFrom(*z),
            StaticCondition::CastSelfNamedThisGame => StaticCond::CastSelfNamedThisGame,
            StaticCondition::Night => StaticCond::Night,
            StaticCondition::YourMainPhase => StaticCond::YourMainPhase,
            StaticCondition::YourCombatPhase => StaticCond::YourCombatPhase,
            StaticCondition::FirstCombatPhase => StaticCond::FirstCombatPhase,
            StaticCondition::FirstEndStep => StaticCond::FirstEndStep,
            StaticCondition::FirstUpkeep => StaticCond::FirstUpkeep,
            StaticCondition::NotBeingDeclaredAttacker => StaticCond::NotBeingDeclaredAttacker,
            StaticCondition::HostCombatDamagedCreature => {
                StaticCond::HostCombatDamagedCreature { not: false }
            }
            StaticCondition::SourceDamagedThatPlayer(n) => StaticCond::SourceDamagedThatPlayer(*n),
            StaticCondition::NthResolution(n) => StaticCond::NthResolution {
                n: *n,
                again: false,
            },
            StaticCondition::Happened { count, cmp, n } => match count.filter.as_deref() {
                Some(f) => match count.kind {
                    TurnEvent::Attacked if *n == 1 => StaticCond::AttackedWith(self.filter(f)),
                    TurnEvent::CombatAttacked => {
                        StaticCond::AttackedThisCombat(vec![self.filter(f)])
                    }
                    TurnEvent::Attacked => StaticCond::AttackedWithAtLeast(self.filter(f), *n),
                    TurnEvent::Entered if *n != 1 => StaticCond::EnteredAtLeast {
                        filter: self.filter(f),
                        n: *n,
                        had: false,
                    },
                    TurnEvent::Entered => StaticCond::EnteredWith {
                        filter: self.filter(f),
                        had: false,
                    },
                    TurnEvent::Sacrificed => StaticCond::SacrificedWith {
                        filter: self.filter(f),
                        n: (*n != 1).then_some(*n),
                        have: false,
                    },
                    _ => StaticCond::CastThisTurn {
                        filter: unowned(f),
                        at_least: *n,
                        other: count.other,
                    },
                },
                None => happened(count, *cmp, *n),
            },
            StaticCondition::SourceHistory(what) => StaticCond::SourceHistory {
                what: *what,
                not: false,
            },

            StaticCondition::EarlyTurn(_) => StaticCond::EarlyTurn,
            StaticCondition::SourceExiled => StaticCond::SourceExiled,
            StaticCondition::SourceSuspended => StaticCond::SourceSuspended,
            StaticCondition::SourceInGraveyard => StaticCond::SourceInGraveyard,
            StaticCondition::ThisOnBattlefield => StaticCond::SourceOnBattlefield,
            StaticCondition::OpponentNoncombatLastTurn => StaticCond::OpponentNoncombatLastTurn,
            StaticCondition::LostLifeLastTurn(who) => StaticCond::LostLifeLastTurn {
                opponent: *who != TurnWho::You,
            },
            StaticCondition::CreatureEnteredLastTurn => StaticCond::CreatureEnteredLastTurn,
            StaticCondition::MoreCardsInHand => StaticCond::MoreCardsInHand,
            StaticCondition::OpponentPoison(n) => StaticCond::OpponentPoison(*n),
            StaticCondition::OwnCardInExile => StaticCond::OwnCardInExile,
            StaticCondition::OpponentOwnsCardInExile => StaticCond::OpponentOwnsCardInExile,
            StaticCondition::PlayedLandThisTurn => StaticCond::PlayedLandThisTurn,
            StaticCondition::OpponentHasMoreBy { what, by } => StaticCond::OpponentHasMoreBy {
                what: *what,
                by: *by,
            },
            StaticCondition::MoreThanEach(w) => StaticCond::MoreThanEach(*w),
            StaticCondition::YouDefending => StaticCond::YouDefending,
            StaticCondition::TargetControllerPoison { n, at_least } => {
                StaticCond::TargetControllerPoison {
                    n: *n,
                    at_least: *at_least,
                }
            }
            StaticCondition::RingBearer { source } => StaticCond::RingBearer {
                this: *source,
                not: false,
            },
            StaticCondition::YourLibraryAtLeast(n) => StaticCond::YourLibraryAtLeast(*n),
            StaticCondition::AnyGraveyardAtLeast(n) => StaticCond::AnyGraveyardAtLeast {
                n: *n,
                single: false,
            },
            StaticCondition::EachPlayerLifeAtMost(n) => StaticCond::EachPlayerLifeAtMost(*n),
            StaticCondition::OwnInExile(f) => StaticCond::OwnInExile(self.filter(f)),
            StaticCondition::ExiledWith(n) => StaticCond::ExiledWith(*n),
            StaticCondition::TypesExiledWith(n) => StaticCond::TypesExiledWith(*n),
            StaticCondition::ExiledWithShareType => StaticCond::ExiledWithShareType,
            StaticCondition::Monarch => StaticCond::Monarch,
            StaticCondition::CompletedDungeon => StaticCond::CompletedDungeon,
            StaticCondition::CityBlessing => StaticCond::CityBlessing,
            StaticCondition::NoExtraTurnBegun => StaticCond::NoExtraTurnBegun,
            StaticCondition::ExtraTurn => StaticCond::ExtraTurn,
            StaticCondition::EnduringStory => StaticCond::EnduringStory,
            StaticCondition::NoEnduringStory => StaticCond::NoEnduringStory,
            StaticCondition::MaxSpeed => StaticCond::MaxSpeed,
            StaticCondition::TotalPower(n) => StaticCond::TotalPower(*n),
            StaticCondition::DifferentPowers(n) => StaticCond::DifferentPowers(*n),
            StaticCondition::During(t) => StaticCond::During(*t),
            StaticCondition::ManaSpent {
                kind,
                at_least,
                that,
            } => StaticCond::ManaSpent {
                kind: *kind,
                at_least: *at_least,
                that: *that,
            },
            StaticCondition::ActivationSpent { kind, n, exactly } => StaticCond::ActivationSpent {
                kind: *kind,
                n: *n,
                exactly: *exactly,
            },
            StaticCondition::ActivatedThisTurn(n) => StaticCond::ActivatedThisTurn(*n),
            StaticCondition::HandExactly(n) => StaticCond::HandExactly(*n),
            StaticCondition::CardsInHand { n, at_most } => StaticCond::CardsInHand {
                n: *n,
                at_most: *at_most,
                your: false,
            },
            StaticCondition::NoCardInHand(f) => StaticCond::NoCardInHand(self.filter(f)),
            StaticCondition::EachHandEmpty => StaticCond::EachHandEmpty,
            StaticCondition::LibraryAtMost(n) => StaticCond::LibraryAtMost(*n),
        }
    }

    fn recipient(r: CoreRecipient) -> Recipient {
        match r {
            CoreRecipient::Target(i) => Recipient::Target(i),
            // A variable group's targets, to the end of the list.
            CoreRecipient::Targets(a, u8::MAX) => Recipient::Target(usize::from(a)),
            CoreRecipient::Targets(a, n) => Recipient::Targets(usize::from(a), usize::from(n)),
            CoreRecipient::You => Recipient::You,
            CoreRecipient::EachOpponent => Recipient::EachOpponent,
            CoreRecipient::Source | CoreRecipient::SourcePermanent => Recipient::Source,
            CoreRecipient::TriggeringObject => Recipient::TriggeringObject,
            CoreRecipient::TriggeringCard => Recipient::TriggeringCard,
            CoreRecipient::TriggeringController => Recipient::TriggeringController { that: false },
            CoreRecipient::TriggeringPlayer => Recipient::TriggeringPlayer,
            CoreRecipient::DefendingPlayer => Recipient::DefendingPlayer,
            CoreRecipient::AttackingPlayer => Recipient::AttackingPlayer,
            CoreRecipient::ControllerOf(i) => Recipient::ControllerOf(i),
            CoreRecipient::OwnerOf(i) => Recipient::OwnerOf(i),
            CoreRecipient::SourceOwner => Recipient::SourceOwner,
            CoreRecipient::EachCreature => Recipient::EachCreature,
            CoreRecipient::EachPlayer => Recipient::EachPlayer,
            CoreRecipient::EachCreatureYouControl => Recipient::EachCreatureYouControl,
            CoreRecipient::EachPermanentYouControl => Recipient::EachPermanentYouControl,
            CoreRecipient::SameObject => Recipient::SameObject,
            CoreRecipient::CreatedObject => Recipient::CreatedObject,
            CoreRecipient::CreatedTokens => Recipient::CreatedTokens,
            CoreRecipient::PutOntoBattlefieldThisWay => Recipient::PutLands,
            CoreRecipient::TappedThisWay => Recipient::TappedToPay,
            CoreRecipient::Group(i) => Recipient::Group(i),
            CoreRecipient::TargetsWhere(a, i) => Recipient::ThoseTargetsWhere(usize::from(a), i),
            CoreRecipient::GroupExceptTarget(t, i) => {
                Recipient::GroupExceptTarget(usize::from(t), i)
            }
            CoreRecipient::RandomOf(i) => Recipient::RandomOf(i),
            CoreRecipient::RandomTarget(a, n) => {
                Recipient::RandomTarget(usize::from(a), usize::from(n))
            }
            CoreRecipient::ExiledWith(i) => Recipient::ExiledWith(i),
            CoreRecipient::Batch(i) => Recipient::Batch(i),
            CoreRecipient::BatchKept => Recipient::BatchKept,
            CoreRecipient::OpponentsWithout(i) => Recipient::OpponentsWithout(i),
            CoreRecipient::PlayersWhere { opponents, test } => {
                Recipient::PlayersWhere { opponents, test }
            }
            CoreRecipient::MostControl(i) => Recipient::MostControl(i),
            CoreRecipient::WithoutMaxSpeed => Recipient::WithoutMaxSpeed,
            CoreRecipient::OpponentsStack => Recipient::OpponentsStack,
            CoreRecipient::OtherSpells => Recipient::OtherSpells,
            CoreRecipient::StackAbilities => Recipient::StackAbilities,
            CoreRecipient::CounteredSources(i) => Recipient::CounteredSources(i),
            CoreRecipient::DamagedThisWay => Recipient::DamagedThisWay,
            CoreRecipient::TriggerSpellCreatures => Recipient::TriggerSpellCreatures,
            CoreRecipient::Rest => Recipient::Rest,
            CoreRecipient::Accepted => Recipient::Declined(crate::ast::Declined {
                player: true,
                tense: crate::ast::DeclinedTense::Does,
                tail: false,
            }),
            CoreRecipient::Declined => Recipient::Declined(crate::ast::Declined {
                player: false,
                tense: crate::ast::DeclinedTense::Didnt,
                tail: false,
            }),
            CoreRecipient::TargetAndGroup(t, i) => Recipient::TargetAnd(t, i),
            CoreRecipient::AttachedAndSharing(i) => Recipient::AttachedAnd(i),
            CoreRecipient::YouAndGroup(i) => Recipient::YouAnd(i),
            CoreRecipient::Attached => Recipient::Attached,
            CoreRecipient::AttachedController => Recipient::AttachedController,
            CoreRecipient::AttachedOwner => Recipient::AttachedOwner,
            CoreRecipient::ChosenPlayer => Recipient::ChosenPlayer,
            CoreRecipient::ChosenLinked => Recipient::ChosenLinked,
            CoreRecipient::BlockingIt => Recipient::BlockingIt,
            CoreRecipient::Convoked => Recipient::Convoked,
            CoreRecipient::ExiledCard => Recipient::ExiledCard,
            CoreRecipient::ExiledCardOwner => Recipient::ExiledCardOwner,
            CoreRecipient::Granter => Recipient::Granter,
            CoreRecipient::GranterController => Recipient::GranterController,
            CoreRecipient::SourceController => Recipient::SourceController,
            CoreRecipient::OthersThanTriggeringPlayer => Recipient::OthersThanTriggeringPlayer,
            // Only `Effect::MayCastExiled` names the cards exiled this way,
            // decompiled whole below; elsewhere "them" is the nearest
            // wording.
            CoreRecipient::ThoseSpells => Recipient::Those(crate::ast::Those::Spells),
            CoreRecipient::ThoseObjects
            | CoreRecipient::ExiledThisWay
            | CoreRecipient::ExiledThisWayYoursAndLesser => {
                Recipient::Those(crate::ast::Those::Them)
            }
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per sentence pair
    fn sentences(&self, effects: &[CoreEffect]) -> Vec<Sentence> {
        let mut out = Vec::new();
        let mut sized = None;
        for e in effects {
            // CR 611.2b: one sentence with its duration.
            if let CoreEffect::Lasting { lasting, effects } = e {
                let mut s = Sentence::new(
                    effects
                        .iter()
                        .map(|e| match (lasting, self.effect(e)) {
                            // "Until your next turn, instant and sorcery
                            // spells you cast cost {1} less to cast."
                            (
                                antikythera_core::card::Lasting::YourNextTurn,
                                Effect::SpellsThisTurn {
                                    filter,
                                    less: antikythera_core::card::Num::N(n),
                                    affinity: None,
                                    next: false,
                                },
                            ) => Effect::SpellsCost {
                                filter,
                                opponents: false,
                                n,
                            },
                            (_, e) => e,
                        })
                        .collect(),
                );
                s.lasting = Some(*lasting);
                out.push(s);
                continue;
            }
            // "Then repeat this process X more times."
            // "If the exiled card is a land card, repeat this process.":
            // the process's sentences in place.
            if let CoreEffect::RepeatProcessWhile(effects) = e {
                out.extend(self.sentences(effects));
                continue;
            }
            // "double target creature's power X times" (Exponential
            // Growth).
            if let CoreEffect::Repeat {
                extra,
                effects,
                exact: true,
            } = e
                && let [d @ CoreEffect::DoublePt { .. }] = effects.as_slice()
                && let Effect::DoublePt {
                    to,
                    toughness,
                    of,
                    triple,
                    ..
                } = self.effect(d)
            {
                out.push(Sentence::new(vec![Effect::DoublePt {
                    to,
                    toughness,
                    of,
                    triple,
                    times: Some(*extra),
                }]));
                continue;
            }
            if let CoreEffect::Repeat { extra, effects, .. } = e {
                out.extend(self.sentences(effects));
                let mut s = Sentence::new(vec![Effect::Repeat(*extra)]);
                s.then_first = true;
                out.push(s);
                continue;
            }
            if let CoreEffect::Instead { cond, base, alt } = e {
                let cond_ast = match cond {
                    antikythera_core::card::EffectCond::Kicked => crate::ast::InsteadCond::Kicked,
                    antikythera_core::card::EffectCond::Static(i) => {
                        crate::ast::InsteadCond::Static(self.static_cond(self.pool.condition(*i)))
                    }
                    antikythera_core::card::EffectCond::Target { n, filter }
                        if *n == antikythera_core::card::IF_TRIGGER_OBJ =>
                    {
                        crate::ast::InsteadCond::It {
                            filter: self.filter(filter),
                            check: crate::ast::TargetCheck::default(),
                        }
                    }
                    antikythera_core::card::EffectCond::Target { n, filter } => {
                        crate::ast::InsteadCond::Target {
                            n: usize::from(*n),
                            that: true,
                            filter: self.filter(filter),
                        }
                    }
                    antikythera_core::card::EffectCond::ThisWay(c) => {
                        crate::ast::InsteadCond::ThisWay(self.this_way_cond(c))
                    }
                    antikythera_core::card::EffectCond::Did => {
                        unreachable!("`Did` is a check of `IfAny` only")
                    }
                };
                // A dig changed by a later sentence (`instead ... if`).
                if let (
                    [b @ CoreEffect::Dig { .. }],
                    [
                        CoreEffect::Dig {
                            count,
                            take,
                            all,
                            onto,
                            ..
                        },
                    ],
                ) = (base.as_slice(), alt.as_slice())
                {
                    let mut d = self.effect(b);
                    if let (
                        Effect::Dig { alt: slot, .. },
                        CoreEffect::Dig {
                            count: bc,
                            take: bt,
                            all: ba,
                            onto: bo,
                            ..
                        },
                    ) = (&mut d, b)
                    {
                        *slot = Some(Box::new(crate::ast::DigAlt {
                            cond: cond_ast,
                            wording: crate::ast::InsteadWording::Trail,
                            count: (count != bc).then_some(*count),
                            take: (take != bt).then_some(*take),
                            all: *all && !*ba,
                            onto: if onto == bo { None } else { *onto },
                            end: false,
                            rest: false,
                            label: None,
                            otherwise: false,
                        }));
                    }
                    out.push(Sentence::new(vec![d]));
                    continue;
                }
                // An impulse whose count a later sentence changes.
                if let (
                    [b @ CoreEffect::ExilePlayable { count: bc, .. }],
                    [CoreEffect::ExilePlayable { count, .. }],
                ) = (base.as_slice(), alt.as_slice())
                {
                    let mut d = self.effect(b);
                    if let Effect::ExilePlayable { alt: slot, .. } = &mut d
                        && count != bc
                    {
                        *slot = Some(Box::new((cond_ast, *count)));
                    }
                    out.push(Sentence::new(vec![d]));
                    continue;
                }
                out.extend(self.sentences(base));
                out.push(Sentence::new(vec![Effect::Instead {
                    cond: cond_ast,
                    wording: crate::ast::InsteadWording::Trail,
                    label: None,
                    effects: self.sentences(alt),
                }]));
                continue;
            }
            // "When you win the flip, ..." / "When you lose the flip, ...".
            if let CoreEffect::FlipCoin { won, lost, .. } = e
                && (matches!(won.as_slice(), [CoreEffect::Reflexive(_)]) || !lost.is_empty())
            {
                out.push(Sentence::new(vec![Effect::FlipCoin]));
                for (w, branch) in [(true, won), (false, lost)] {
                    if let [r @ CoreEffect::Reflexive(_)] = branch.as_slice() {
                        out.push(Sentence::new(vec![Effect::WhenFlip {
                            won: w,
                            reflexive: Box::new(self.effect(r)),
                        }]));
                    }
                }
                continue;
            }
            if let CoreEffect::FlipCoin { won, .. } = e
                && !won.is_empty()
            {
                out.push(Sentence::new(vec![Effect::FlipCoin]));
                out.push(Sentence::new(vec![Effect::IfWonFlip(self.sentences(won))]));
                continue;
            }
            if let CoreEffect::Clash { won } = e
                && !won.is_empty()
            {
                out.push(Sentence::new(vec![Effect::Clash]));
                out.push(Sentence::new(vec![Effect::IfWonClash(self.sentences(won))]));
                continue;
            }
            // "an X/X ... token, where X is ...": X is fixed first.
            if let CoreEffect::TokenPtX(n) = e {
                sized = Some(*n);
                continue;
            }
            if let Some(n) = sized.take()
                && let CoreEffect::CreateToken { .. } = e
            {
                let mut c = self.effect(e);
                if let Effect::CreateToken { sized, .. } = &mut c {
                    *sized = Some(n);
                }
                out.push(Sentence::new(vec![c]));
                continue;
            }
            // "becomes a 4/4 Spirit artifact creature that's no longer an
            // Equipment": after its `Animate`.
            if let CoreEffect::LoseSubtype { subtype, .. } = e
                && let Some(last) = out
                    .last_mut()
                    .and_then(|s: &mut Sentence| s.effects.last_mut())
                && matches!(last, Effect::Animate { .. })
            {
                let animate = std::mem::replace(last, Effect::Clash);
                *last = Effect::AnimateNoLonger {
                    animate: Box::new(animate),
                    subtype: self.pool.subtype_name(*subtype).to_string(),
                };
                continue;
            }
            // "create a ... token that's tapped and attacking".
            if matches!(e, CoreEffect::CreatedAttack)
                && let Some(
                    Effect::CreateToken { attacking, .. }
                    | Effect::CreateTokenCopy { attacking, .. },
                ) = out
                    .last_mut()
                    .and_then(|s: &mut Sentence| s.effects.last_mut())
            {
                *attacking = true;
                continue;
            }
            // "create a ... token that's blocking that creature".
            if let CoreEffect::CreatedBlock { what } = e
                && let Some(Effect::CreateToken { blocking, .. }) = out
                    .last_mut()
                    .and_then(|s: &mut Sentence| s.effects.last_mut())
            {
                *blocking = Some(Self::recipient(*what));
                continue;
            }
            // "for each opponent, create a tapped token that's a copy of
            // ... attacking that opponent".
            if matches!(e, CoreEffect::CreatedAttackOpponent)
                && let Some(Effect::CreateTokenCopy { each_opponent, .. }) = out
                    .last_mut()
                    .and_then(|s: &mut Sentence| s.effects.last_mut())
            {
                *each_opponent = true;
                continue;
            }
            // "... onto the battlefield tapped and attacking".
            if matches!(e, CoreEffect::EnteredAttack)
                && let Some(
                    Effect::ReturnToBattlefield { attacking, .. }
                    | Effect::PutFromHand { attacking, .. },
                ) = out
                    .last_mut()
                    .and_then(|s: &mut Sentence| s.effects.last_mut())
            {
                *attacking = true;
                continue;
            }
            out.push(Sentence::new(vec![self.effect(e)]));
        }
        out
    }

    #[allow(clippy::too_many_lines)]
    fn effect(&self, e: &CoreEffect) -> Effect {
        let r = Self::recipient;
        match e {
            CoreEffect::DealDamage { amount, to } => Effect::DealDamage {
                amount: *amount,
                to: vec![r(*to)],
                by: Recipient::Source,
                that_amount: false,
            },
            CoreEffect::Pump {
                power,
                toughness,
                to,
            } => Effect::Pump {
                power: *power,
                toughness: *toughness,
                to: r(*to),
            },
            CoreEffect::Destroy { to } => Effect::Destroy {
                to: vec![r(*to)],
                no_regen: false,
                joined: false,
                this_way: false,
                named: crate::ast::RegenNoun::Pronoun,
            },
            CoreEffect::DestroyNoRegen { to } => Effect::Destroy {
                to: vec![r(*to)],
                no_regen: true,
                joined: false,
                this_way: false,
                named: crate::ast::RegenNoun::Pronoun,
            },
            CoreEffect::GainLife { amount, who } => Effect::GainLife {
                amount: *amount,
                who: r(*who),
            },
            CoreEffect::LoseLife { amount, who } => Effect::LoseLife {
                amount: *amount,
                who: r(*who),
            },
            CoreEffect::LoseHalfLife { who } => Effect::LoseHalfLife { who: r(*who) },
            CoreEffect::DamageFromEachToOwn {
                source,
                amount,
                attached,
            } => Effect::GroupDamagesOwn {
                by: r(*source),
                amount: *amount,
                attached: *attached,
            },
            CoreEffect::LoseGame { who } => Effect::LoseGame { who: r(*who) },
            CoreEffect::DrawCards { count, who } => Effect::DrawCards {
                count: *count,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
            },
            CoreEffect::Mill { count, who } => Effect::Mill {
                count: *count,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
            },
            CoreEffect::AddCountersCapped {
                kind,
                count,
                to,
                cap,
            } => Effect::AddCountersCapped {
                kind: *kind,
                count: *count,
                to: r(*to),
                cap: *cap,
            },
            CoreEffect::AddCounters { kind, count, to } => Effect::AddCounters {
                kind: *kind,
                count: *count,
                to: r(*to),
            },
            CoreEffect::CountersEachColor {
                kind,
                count,
                filter,
                win_at,
            } => Effect::CountersEachColor {
                kind: *kind,
                count: *count,
                filter: self.filter(filter),
                win_at: *win_at,
            },
            CoreEffect::AddCountersOneOf { kind, count, of } => Effect::AddCountersOneOf {
                kind: *kind,
                count: *count,
                of: r(*of),
                either: false,
            },
            CoreEffect::DealDamageEvenly { amount, to } => Effect::DealDamageEvenly {
                amount: *amount,
                to: r(*to),
            },
            CoreEffect::DealDamageDivided { amount, to } => Effect::DealDamageDivided {
                amount: *amount,
                to: r(*to),
            },
            CoreEffect::DistributeCounters { kind, count, to } => Effect::DistributeCounters {
                kind: *kind,
                count: *count,
                to: r(*to),
            },
            CoreEffect::RemoveCounters { kind, count, to } => Effect::RemoveCounters {
                kind: *kind,
                count: *count,
                to: r(*to),
            },
            CoreEffect::RemoveAllCounters { to } => Effect::RemoveAllCounters { to: r(*to) },
            CoreEffect::KeywordCountersFrom { from, kinds } => Effect::KeywordCountersFrom {
                from: r(*from),
                kinds: kinds.clone(),
            },
            CoreEffect::AddCounterChosen { to } => Effect::AddCounterChosen {
                to: r(*to),
                additional: false,
            },
            CoreEffect::AddOrRemoveEachKind { to } => Effect::AddOrRemoveEachKind { to: r(*to) },
            CoreEffect::ChosenCounterKind { kinds, to } => Effect::ChosenCounterKind {
                kinds: kinds.clone(),
                to: r(*to),
            },
            CoreEffect::RandomCounterKind { kinds, to } => Effect::RandomCounterKind {
                kinds: kinds.clone(),
                to: r(*to),
            },
            CoreEffect::TriggerAgainWhileTapped { to } => {
                Effect::TriggerAgainWhileTapped { to: r(*to) }
            }
            CoreEffect::RemoveCounterChosen {
                to,
                up_to,
                up_to_x,
                kind,
            } => Effect::RemoveCounterChosen {
                to: r(*to),
                up_to: *up_to,
                up_to_x: *up_to_x,
                kind: *kind,
            },
            CoreEffect::ReturnToHand { what } => Effect::ReturnToHand {
                what: vec![r(*what)],
                owner_hand: false,
                your_hand: false,
                put: false,
            },
            CoreEffect::ReturnToBattlefield {
                what,
                counters,
                tapped,
                under_you,
                under_opponent,
                attached,
                more,
                if_creature,
                transformed,
            } => Effect::ReturnToBattlefield {
                what: r(*what),
                counters: *counters,
                tapped: *tapped,
                under_you: *under_you,
                under_opponent: *under_opponent,
                attached: attached.map(r),
                put: false,
                attacking: false,
                additional: *if_creature,
                more: *more,
                if_creature: *if_creature,
                if_creature_late: false,
                if_creature_way: false,
                transformed: *transformed,
                owners: false,
                front_up: false,
                first: false,
                enters_attacking: false,
                no_zone: false,
            },
            CoreEffect::Regenerate { to } => Effect::Regenerate { to: r(*to) },
            // The second half of assimilate, after the move.
            CoreEffect::Assimilated { to, .. } => Effect::Assimilate { what: r(*to) },
            CoreEffect::Exile { what } | CoreEffect::ExileLinked { what, until: false } => {
                Effect::Exile {
                    what: vec![r(*what)],
                }
            }
            CoreEffect::ExileLinked { what, until: true } => Effect::ExileUntil { what: r(*what) },
            CoreEffect::ExileUntilHost { what, host } => Effect::ExileUntilHost {
                what: r(*what),
                host: r(*host),
            },
            CoreEffect::ExileAllGraveyards => Effect::ExileAllGraveyards,
            CoreEffect::BattlefieldAndGraveyards { group, to_hand } => {
                Effect::BattlefieldAndGraveyards {
                    filter: self.filter(self.pool.filter(*group)),
                    to_hand: *to_hand,
                }
            }
            CoreEffect::SuspendSpell(n) => Effect::SuspendSpell(*n),
            CoreEffect::SuspendSelf(n) => Effect::SuspendSelf(*n),
            CoreEffect::SuspendCard { what, n } => Effect::SuspendCard {
                what: Self::recipient(*what),
                n: *n,
            },
            CoreEffect::ExileGraveyard { who, filter, hand } => Effect::ExileGraveyard {
                who: r(*who),
                filter: filter.as_ref().map(|f| self.filter(f)),
                hand: *hand,
            },
            CoreEffect::Sacrifice { what } => Effect::Sacrifice { what: r(*what) },
            CoreEffect::SacrificeBy { who, what } => Effect::SacrificeBy {
                who: r(*who),
                what: r(*what),
            },
            CoreEffect::Tap { to } => Effect::Tap { to: vec![r(*to)] },
            CoreEffect::TapOrUntap { to } => Effect::TapOrUntap { to: r(*to) },
            CoreEffect::BanOwnerName { what } => Effect::BanOwnerName { what: r(*what) },
            CoreEffect::ExileSameName { what, any, draw } => Effect::ExileSameName {
                what: r(*what),
                any: *any,
                draw: *draw,
            },
            CoreEffect::ExileChosenName {
                who,
                limit,
                per_hand,
            } => Effect::ExileChosenName {
                who: r(*who),
                limit: *limit,
                per_hand: per_hand.map(|p| match p {
                    antikythera_core::card::PerHandExiled::Draw => crate::ast::PerHand::Draw,
                    antikythera_core::card::PerHandExiled::Create(t) => {
                        crate::ast::PerHand::Create(self.pool.get(t).name.clone())
                    }
                }),
            },
            CoreEffect::BanChosenName { opponents, lands } => Effect::BanChosenName {
                opponents: opponents.then_some(true),
                lands: *lands,
                late: false,
            },
            CoreEffect::NextSpellLess(n) => Effect::NextSpellLess(*n),
            CoreEffect::NextSpellFree(f) => Effect::NextSpellFree(self.filter(f)),
            CoreEffect::SpellsFreeThisTurn(_) => Effect::SpellsFreeThisTurn,
            CoreEffect::OutsidePlayThisTurn => Effect::OutsidePlayThisTurn,
            CoreEffect::SpellsMoreThisTurn {
                who: antikythera_core::card::Recipient::EachOpponent,
                more,
                spells,
            } => Effect::SpellsCost {
                filter: self.filter(spells),
                opponents: true,
                n: *more,
            },
            CoreEffect::SpellsMoreThisTurn { more, .. } => Effect::SpellsMoreThisTurn(*more),
            CoreEffect::NextSpellUncounterable => Effect::NextSpellUncounterable,
            CoreEffect::SpellBloodthirst { n, .. } => Effect::SpellBloodthirst(*n),
            CoreEffect::SpellGains { what, keywords: k } => Effect::SpellGains {
                what: r(*what),
                keywords: keywords(*k),
            },
            CoreEffect::SpellEntersWith { what, count, kind } => Effect::SpellEntersWith {
                what: r(*what),
                count: *count,
                kind: *kind,
            },
            CoreEffect::EntersWith { kind, count } => Effect::EntersWith {
                kind: *kind,
                count: *count,
            },
            CoreEffect::SpellsThisTurn {
                spells,
                grant: Some(g),
                next: true,
                ..
            } if g.keywords.contains(antikythera_core::card::Keyword::Flash) => {
                Effect::NextSpellFlash {
                    filter: self.filter(spells),
                    play: false,
                }
            }
            CoreEffect::SpellsThisTurn {
                spells,
                grant: Some(g),
                next: true,
                ..
            } if g.keywords.contains(antikythera_core::card::Keyword::Improvise)
                || g.keywords.contains(antikythera_core::card::Keyword::Convoke) =>
            {
                Effect::NextSpellHas {
                    filter: self.filter(spells),
                    keyword: if g.keywords.contains(antikythera_core::card::Keyword::Improvise) {
                        antikythera_core::card::Keyword::Improvise
                    } else {
                        antikythera_core::card::Keyword::Convoke
                    },
                }
            }
            CoreEffect::SpellsThisTurn {
                spells,
                less,
                grant,
                next,
            } => Effect::SpellsThisTurn {
                filter: self.filter(spells),
                less: *less,
                affinity: grant
                    .as_ref()
                    .and_then(|g| g.affinity.as_ref())
                    .map(|f| self.filter(f)),
                next: *next,
            },
            CoreEffect::ExtraLandPlays(n) => Effect::ExtraLandPlays(*n),
            CoreEffect::FaceDownSpellsLess(n) => Effect::FaceDownSpellsLess(*n),
            CoreEffect::Goad { what } => Effect::Goad {
                what: r(*what),
                spelled: false,
            },
            CoreEffect::ExileOnLeave { what } => Effect::ExileOnLeave {
                what: r(*what),
                granted: false,
            },
            CoreEffect::TurnFaceUp { what } => Effect::TurnFaceUp { what: r(*what) },
            CoreEffect::TurnFaceDown { what } => Effect::TurnFaceDown { what: r(*what) },
            CoreEffect::LookAtFaceDown { what } => Effect::LookAtFaceDown { what: r(*what) },
            CoreEffect::RevealFaceDown { what } => Effect::RevealFaceDown { what: r(*what) },
            CoreEffect::FlickerWith { also } => Effect::FlickerWith {
                also: self.filter(also),
            },
            CoreEffect::ReturnFaceDown {
                what,
                yours,
                either,
            } => Effect::ReturnFaceDown {
                what: r(*what),
                yours: *yours,
                either: *either,
            },
            CoreEffect::ReturnFaceDownTurnUp { what } => {
                Effect::ReturnFaceDownTurnUp { what: r(*what) }
            }
            CoreEffect::LookAtPlayer { who } => Effect::LookAtPlayer { who: r(*who) },
            CoreEffect::UntilYourNextTurn { to, parts }
                if parts.as_slice() == [Modification::AddKeywords(KeywordSet::DETAINED)] =>
            {
                Effect::Detain {
                    what: r(*to),
                    spelled: false,
                }
            }
            CoreEffect::Untap { to } => Effect::Untap {
                to: vec![r(*to)],
                you: false,
            },
            CoreEffect::RemoveFromCombat { what } => Effect::RemoveFromCombat { what: r(*what) },
            CoreEffect::BecomeBlocked { what } => Effect::BecomeBlocked { what: r(*what) },
            CoreEffect::Grant { keywords: k, to } => Effect::Grant {
                keywords: keywords(*k),
                to: r(*to),
                each: false,
                no_also: false,
                each_combat: false,
            },
            CoreEffect::GainControl { of, forever } => Effect::GainControl {
                of: r(*of),
                forever: *forever,
                you: false,
            },
            CoreEffect::Attach { what, to } => Effect::Attach {
                what: r(*what),
                to: r(*to),
            },
            CoreEffect::Unattach { what } => Effect::Unattach { what: r(*what) },
            CoreEffect::CreateToken {
                token,
                count,
                tapped,
                who,
                attached,
            } => Effect::CreateToken {
                token: self.pool.get(*token).name.clone(),
                count: *count,
                tapped: *tapped,
                attacking: false,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
                it_has: false,
                attached: attached.map(r),
                sized: None,
                blocking: None,
            },
            CoreEffect::CreateTokenCopy {
                of,
                except,
                count,
                tapped,
                who,
                except_from,
            } => Effect::CreateTokenCopy {
                of: r(*of),
                except: *except,
                count: *count,
                tapped: *tapped,
                attacking: false,
                trailing: false,
                token_enters: false,
                who: who.map(r),
                each_opponent: false,
                alt_except: except_from.is_some(),
            },
            CoreEffect::CastCopy {
                what,
                free,
                among,
                times,
            } => Effect::CastCopy {
                what: r(*what),
                free: *free,
                times: *times,
                wording: crate::ast::CopyCastWording::Sentences,
                many: match among {
                    antikythera_core::card::CopyAmong::Each => crate::ast::CopyMany::One,
                    antikythera_core::card::CopyAmong::UpTo(n) => crate::ast::CopyMany::UpTo(*n),
                    antikythera_core::card::CopyAmong::TotalMv(n) => crate::ast::CopyMany::TotalMv(*n),
                    antikythera_core::card::CopyAmong::Must => crate::ast::CopyMany::Must,
                },
            },
            CoreEffect::CopyForEachTarget { among, one } => Effect::CopyForEachTarget {
                among: r(*among),
                the: !*one,
                one: *one,
            },
            CoreEffect::CopySpells {
                what,
                times,
                new_targets,
                except,
            } => Effect::CopySpells {
                what: r(*what),
                times: *times,
                new_targets: *new_targets,
                except: *except,
                and_may: false,
                targets_at: crate::ast::NewTargetsAt::Copy,
            },
            CoreEffect::BecomeCopy {
                of,
                except,
                who,
                until,
            } => Effect::BecomeCopy {
                of: r(*of),
                except: *except,
                who: who.map_or(Recipient::Source, r),
                until: *until,
            },
            CoreEffect::CreateEmblem { emblem, who } => Effect::CreateEmblem {
                emblem: self.pool.get(*emblem).name.clone(),
                who: who.map(r),
            },
            CoreEffect::Counter { to, dest } => Effect::Counter {
                to: r(*to),
                dest: *dest,
            },
            CoreEffect::ChangeTarget { what } => Effect::ChangeTarget { what: r(*what) },
            CoreEffect::TypeChange {
                to,
                add,
                types,
                supertype,
            } => Effect::TypeChange {
                to: r(*to),
                add: *add,
                types: types.iter().collect(),
                supertype: *supertype,
            },
            CoreEffect::ChangeTargetTo { what, to } => Effect::ChangeTargetTo {
                what: r(*what),
                to: r(*to),
            },
            CoreEffect::ChangeTargetToThis { what, a } => Effect::ChangeTargetToThis {
                what: r(*what),
                a: *a,
            },
            CoreEffect::NewTargets { what, how } => Effect::NewTargets {
                what: r(*what),
                how: *how,
            },
            CoreEffect::CounterUnlessPays {
                to,
                mana,
                x,
                dest,
                discard,
            } => Effect::CounterUnlessPays {
                to: r(*to),
                mana: mana.clone(),
                x: *x,
                dest: *dest,
                discard: *discard,
            },
            CoreEffect::Scry {
                count,
                who: CoreRecipient::You,
            } => Effect::Scry(*count),
            CoreEffect::Fateseal { count } => Effect::Fateseal(*count),
            CoreEffect::ExchangeHandGraveyard => Effect::ExchangeHandGraveyard,
            CoreEffect::RedistributeLife => Effect::RedistributeLife,
            CoreEffect::BecomeDayNight { night } => Effect::BecomeDayNight { night: *night },
            CoreEffect::Scry { count, who } => Effect::ScryEach {
                who: Self::recipient(*who),
                count: *count,
                may: false,
            },
            CoreEffect::AddMana(m) => Effect::AddMana(m.clone()),
            CoreEffect::AddManaOneOf(m) => Effect::AddManaOneOf(m.clone()),
            // A count of the chosen color is the resolution's choice (the
            // permanent's own choice with a count compiles to `Any`).
            CoreEffect::AddManaTimes {
                mana: antikythera_core::mana::Mana::Chosen,
                count: count @ antikythera_core::card::Num::Count(_),
            } => Effect::AddManaResolvedColor { count: *count },
            CoreEffect::AddManaTimes { mana, count } => Effect::AddManaTimes {
                mana: *mana,
                count: *count,
            },
            CoreEffect::AddManaCombination {
                count,
                colors,
                different,
            } => Effect::AddManaCombination {
                count: *count,
                colors: *colors,
                different: *different,
                listed: false,
            },
            CoreEffect::AddManaTwoColors(n) => Effect::AddManaTwoColors(*n),
            CoreEffect::AddManaLandCould {
                whose,
                basic,
                any_type,
                gate,
                times,
            } => Effect::AddManaLandCould {
                whose: *whose,
                basic: *basic,
                any_type: *any_type,
                gate: *gate,
                times: *times,
            },
            CoreEffect::AddManaCommander { rider } => Effect::AddManaCommander { rider: *rider },
            CoreEffect::AddManaProduced => Effect::AddManaProduced,
            CoreEffect::AddManaExiledColors => Effect::AddManaExiledColors,
            CoreEffect::AddManaOneOfTimes { colors, count } => Effect::AddManaOneOfTimes {
                mana: colors.iter().map(antikythera_core::mana::Mana::Colored).collect(),
                count: *count,
                each: false,
            },
            CoreEffect::AddManaColorsAmong(f) => Effect::AddManaColorsAmong(self.filter(f)),
            CoreEffect::AddManaEachExiledColor => Effect::AddManaCraftColors,
            CoreEffect::AddManaColorAmong { filter, graveyard } => Effect::AddManaColorAmong {
                filter: self.filter(filter),
                graveyard: *graveyard,
            },
            CoreEffect::AddManaSourceColor => Effect::AddManaSourceColor,
            CoreEffect::DoublePool => Effect::DoublePool,
            CoreEffect::SpellGainsForever(k) => Effect::SpellGainsForever(keywords(*k)),
            CoreEffect::SpellUncounterable => Effect::SpellUncounterable,
            CoreEffect::TargetUncounterable(to) => Effect::TargetUncounterable(r(*to)),
            CoreEffect::PumpVar {
                power,
                toughness,
                times,
                to,
            } => Effect::PumpVar {
                power: *power,
                toughness: *toughness,
                times: *times,
                to: r(*to),
            },
            CoreEffect::PutInGraveyard { what } => Effect::PutInGraveyard(r(*what), false),
            CoreEffect::PutInLibrary { what, place } => Effect::PutInLibrary {
                what: r(*what),
                place: *place,
                // A choice is the owner's to make, so it names them.
                wording: if matches!(
                    place,
                    antikythera_core::card::LibraryPlace::TopOrBottom
                        | antikythera_core::card::LibraryPlace::FromTopOrBottom(_)
                ) {
                    crate::ast::LibraryWording::Owner
                } else {
                    crate::ast::LibraryWording::Put
                },
            },
            CoreEffect::SacrificeChosen { who, filter, count } => Effect::SacrificeChosen {
                who: r(*who),
                count: *count,
                filter: self.filter(filter),
                and: None,
                choice_first: false,
                bare: false,
            },
            CoreEffect::Strip { keywords: k, to } => Effect::Strip {
                keywords: keywords(*k),
                to: r(*to),
            },
            CoreEffect::RevealHand { who } => Effect::RevealHand { who: r(*who) },
            CoreEffect::RevealRandom { who } => Effect::RevealRandom { who: r(*who) },
            CoreEffect::DiscardRandom { count, who } => Effect::DiscardRandom {
                count: *count,
                who: Some(r(*who)),
                another: false,
            },
            CoreEffect::FlipCoin { .. } => Effect::FlipCoin,
            CoreEffect::FlipCoins(n) => Effect::FlipCoins(*n),
            CoreEffect::FlipUntilLose => Effect::FlipUntilLose,
            CoreEffect::FlipUntilLoseOrStop { .. } => Effect::FlipUntilLoseOrStop,
            CoreEffect::DestroyOnTails { to } => Effect::DestroyOnTails(r(*to)),
            CoreEffect::ScrambleControl { of } => Effect::ScrambleControl(r(*of)),
            CoreEffect::RandomGraveyardCard => Effect::RandomGraveyardCard,
            CoreEffect::RevealRandomLandOrCast { who } => Effect::RevealRandomLandOrCast(r(*who)),
            CoreEffect::ReorderGraveyard => Effect::ReorderGraveyard,
            CoreEffect::SearchRandomOfDifferent { filter, n } => Effect::SearchRandomOfDifferent {
                filter: self.filter(filter),
                n: *n,
            },
            CoreEffect::IfRolledAtLeast(n, then) => {
                Effect::IfRolledAtLeast(*n, self.sentences(then))
            }
            CoreEffect::SacrificeRandomUntilLand { who } => {
                Effect::SacrificeRandomUntilLand(r(*who))
            }
            CoreEffect::FlipDamageUntilHeads { with } => Effect::FlipDamageUntilHeads(r(*with)),
            CoreEffect::LookExileRandom { look, exile } => Effect::LookExileRandom {
                look: *look,
                exile: *exile,
            },
            CoreEffect::RevealRandomDiscardNonland { who, count } => {
                Effect::RevealRandomDiscardNonland {
                    who: r(*who),
                    count: *count,
                }
            }
            CoreEffect::Clash { .. } => Effect::Clash,
            CoreEffect::Vote { options, words } if words.len() != usize::from(*options) => {
                Effect::Vote((1..=*options).map(|i| format!("choice{i}")).collect())
            }
            CoreEffect::Vote { words, .. } => Effect::Vote(words.clone()),
            CoreEffect::VoteReturn { filter } => Effect::VoteReturn(self.filter(filter)),
            CoreEffect::RollDie { sides, rows } => Effect::RollDie {
                sides: u32::from(*sides),
                rows: rows
                    .iter()
                    .map(|row| crate::ast::DieRow {
                        lo: u32::from(row.lo),
                        hi: (row.hi != u8::MAX).then_some(u32::from(row.hi)),
                        effects: self.sentences(&row.effects),
                    })
                    .collect(),
            },
            CoreEffect::PlayerChooses { who, filter } => Effect::PlayerChooses {
                who: r(*who),
                filter: self.filter(filter),
            },
            CoreEffect::ChooseFor(c) => {
                let each_type = c.slots.len() == 6;
                let (filter, count, types) = match c.slots.as_slice() {
                    [one] if !each_type => (
                        self.filter(&one.filter),
                        antikythera_core::card::Num::N(u32::from(one.count)),
                        Vec::new(),
                    ),
                    slots => {
                        let mut base = slots.first().map(|s| s.filter.clone()).unwrap_or_default();
                        base.types = antikythera_core::card::TypeSet::default();
                        let types = if each_type {
                            Vec::new()
                        } else {
                            slots.iter().flat_map(|s| types(s.filter.types)).collect()
                        };
                        (self.filter(&base), antikythera_core::card::Num::N(1), types)
                    }
                };
                Effect::ChooseFor {
                    who: c.who.map_or(Recipient::EachPlayer, r),
                    by: if c.starting_with_you {
                        crate::ast::ChooseBy::StartingWithYou
                    } else if c.by_you {
                        crate::ast::ChooseBy::You
                    } else {
                        crate::ast::ChooseBy::Each
                    },
                    filter,
                    count,
                    up_to: c.up_to,
                    types,
                    each_type,
                    among: c.among.as_ref().map(|f| self.filter(f)),
                    total_power: c.total_power,
                }
            }
            CoreEffect::CantBeTargeted { what, ban } => Effect::CantBeTargeted {
                what: r(*what),
                ban: *ban,
            },
            CoreEffect::PickTarget {
                first,
                by_controller,
                act,
                wording,
            } => Effect::PickTarget {
                first: usize::from(*first),
                by_controller: *by_controller,
                act: *act,
                wording: *wording,
            },
            CoreEffect::ExileChosen { who, filter, count } => Effect::ExileChosen {
                who: r(*who),
                count: *count,
                filter: self.filter(filter),
                graveyard: false,
                chooses: false,
            },
            CoreEffect::ExileFromHand {
                count,
                who,
                graveyard,
                face,
                all,
                filter,
            } => Effect::ExileFromHand {
                count: *count,
                who: r(*who),
                graveyard: *graveyard,
                face: *face,
                all: *all,
                all_cards: false,
                filter: filter.as_ref().map(|f| self.filter(f)),
            },
            CoreEffect::ExileLibrary { who, keep, face } => Effect::ExileLibrary {
                who: match who {
                    CoreRecipient::You => None,
                    w => Some(r(*w)),
                },
                keep: *keep,
                face: *face,
                of_each: false,
            },
            CoreEffect::DrawDiscardDrawn { draw, discard } => Effect::DrawDiscardDrawn {
                draw: *draw,
                discard: *discard,
            },
            CoreEffect::ExileFromGraveyardOrHand {
                who,
                filter,
                hand_only,
            } => Effect::ExileFromGraveyardOrHand {
                who: r(*who),
                filter: self.filter(filter),
                hand_only: *hand_only,
            },
            CoreEffect::DiscardChosen {
                who,
                filter,
                optional,
                exile,
                until,
                top,
                place,
                battlefield,
                picks,
                reveal,
            } => Effect::DiscardChosen {
                who: r(*who),
                filter: filter.as_ref().map(|f| self.filter(f)),
                reveal: *reveal,
                may: *optional,
                look: false,
                exile: exile.then_some(!*until),
                until: *until,
                and_choose: false,
                top: *top,
                place: *place,
                words: if *battlefield {
                    crate::ast::HandWords::Battlefield
                } else if *picks == 2 && *top {
                    crate::ast::HandWords::TopTwo
                } else if *picks == 2 {
                    crate::ast::HandWords::JoinedTwo
                } else {
                    crate::ast::HandWords::Plain
                },
            },
            CoreEffect::Transform { what } => Effect::Transform { what: r(*what) },
            CoreEffect::DiscardAllButOne(who) => Effect::DiscardAllButOne(r(*who)),
            CoreEffect::Flip { what } => Effect::Flip { what: r(*what) },
            CoreEffect::Meld { partner, into } => Effect::Meld {
                pay: None,
                partner: partner.to_string(),
                into: into.to_string(),
            },
            CoreEffect::Search {
                filter,
                count,
                to,
                who,
                may,
                reveal,
                graveyard,
                name,
                more,
            } => Effect::Search {
                graveyard: *graveyard,
                name: name.as_deref().map(str::to_string),
                filter: self.filter(filter),
                count: *count,
                up_to: *count != antikythera_core::card::Num::N(1),
                to: *to,
                reveal: *reveal,
                that_card: false,
                or_card: crate::ast::OrCard::No,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
                may: *may,
                old: false,
                those: false,
                more: more.as_ref().map(|m| {
                    Box::new(crate::ast::SearchMore {
                        slots: m
                            .slots
                            .iter()
                            .map(|(f, n)| (self.filter(f), n.as_deref().map(str::to_string)))
                            .collect(),
                        zones: match (m.hand, m.all) {
                            (false, _) => crate::ast::SearchZones::Library,
                            (true, false) if !*graveyard => crate::ast::SearchZones::HandLibrary,
                            (true, false) => crate::ast::SearchZones::HandOr { comma: true },
                            (true, true) => crate::ast::SearchZones::HandAnd,
                        },
                        different_names: m.different_names,
                        split: m.split.as_ref().map(|(f, to)| (self.filter(f), *to)),
                        wording: if m.field_all_but_one {
                            crate::ast::SearchWording::OfThem
                        } else {
                            crate::ast::SearchWording::Plain
                        },
                        names: crate::ast::NamesWording::With,
                        exactly: false,
                        mana_value_last: false,
                        pick: m.pick.as_ref().map(|p| (p.n, p.by.map(r), p.chosen)),
                        counters: m.counters.map(|(k, n)| (k, n, false)),
                        and_or: false,
                        library: m.library.map(r),
                        attach: m.attach.map(r),
                        split_cond: m.split_cond.map(|(c, to, may)| {
                            (self.static_cond(self.pool.condition(c)), to, may)
                        }),
                    })
                }),
            },
            CoreEffect::Surveil { count } => Effect::Surveil(*count),
            CoreEffect::Discard { count, who } => Effect::Discard {
                count: *count,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
            },
            CoreEffect::HandToLibrary {
                count,
                who,
                bottom,
                shuffle,
            } => Effect::HandToLibrary {
                count: *count,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
                bottom: *bottom,
                shuffle: *shuffle,
            },
            CoreEffect::ShuffleIntoLibrary {
                who,
                hand,
                both,
                filter,
                permanents,
            } => Effect::ShuffleZone {
                permanents: *permanents,
                both: *both,
                who: (*who != CoreRecipient::You).then(|| r(*who)),
                of: None,
                hand: *hand,
                filter: filter.as_ref().map(|f| self.filter(f)),
                cards: *hand && filter.is_none(),
                this: false,
            },
            CoreEffect::Fight { a, b } => Effect::Fight { a: r(*a), b: r(*b) },
            CoreEffect::ToughnessEachOther { a, .. } => {
                let first = match r(*a) {
                    Recipient::Target(i) => i,
                    _ => 0,
                };
                Effect::ToughnessEachOther(Recipient::ThoseTargets(first, 2))
            }
            CoreEffect::DamageFrom { source, amount, to } => Effect::DealDamage {
                amount: *amount,
                to: vec![r(*to)],
                by: match source {
                    CoreRecipient::TriggeringObject => Recipient::TriggeringIt,
                    other => r(*other),
                },
                that_amount: false,
            },
            CoreEffect::Bite { source, to, twice } => Effect::Bite {
                source: r(*source),
                to: r(*to),
                twice: *twice,
            },
            CoreEffect::CastFree {
                what,
                filter,
                max_mv,
                exile,
                play,
                more,
            } => Effect::CastFree {
                what: what.map(r),
                filter: filter.as_ref().map(|f| self.filter(f)),
                max: *max_mv,
                exile: *exile,
                play: *play,
                more: *more,
                exile_words: crate::ast::CastExileWords::Your,
                among: more.owned,
            },
            CoreEffect::Animate {
                to,
                types: t,
                subtypes,
                pt: None,
                colors: None,
                keywords: kws,
                indefinite,
                loses_abilities: true,
                in_addition: false,
                supertype: None,
                name: None,
                size: None,
            } if t.is_empty() && subtypes.is_empty() && kws.is_empty() => {
                Effect::LoseAllAbilities {
                    to: r(*to),
                    indefinite: *indefinite,
                }
            }
            CoreEffect::Animate {
                to,
                types: t,
                subtypes,
                pt,
                colors: c,
                keywords: kws,
                indefinite,
                loses_abilities,
                in_addition,
                supertype,
                name,
                size: _,
            } => Effect::Animate {
                to: r(*to),
                types: types(*t),
                subtypes: subtypes
                    .iter()
                    .map(|s| self.pool.subtype_name(*s).to_string())
                    .collect(),
                pt: *pt,
                base: false,
                colors: c.map(colors).unwrap_or_default(),
                keywords: keywords(*kws),
                indefinite: *indefinite,
                loses_abilities: *loses_abilities,
                in_addition: *in_addition,
                is_word: false,
                ability: None,
                supertype: *supertype,
                name: name.map(|n| self.pool.name_text(n).to_string()),
                gains: false,
                bare: false,
            },
            CoreEffect::BecomeColor {
                to,
                colors: c,
                indefinite,
                in_addition,
            } => Effect::BecomeColor {
                to: r(*to),
                colors: colors(*c),
                indefinite: *indefinite,
                in_addition: *in_addition,
            },
            CoreEffect::BecomeLandType {
                to,
                land,
                indefinite,
            } => Effect::BecomeLandType {
                to: r(*to),
                land: *land,
                indefinite: *indefinite,
            },
            CoreEffect::Choose(kind) => Effect::Choose(self.choice_kind(*kind)),
            CoreEffect::ChooseKept(kind) => Effect::ChooseKept(self.choice_kind(*kind)),
            CoreEffect::WishCard { filter, exile, top } => Effect::WishCard {
                filter: filter.as_deref().map(|f| self.filter(f)),
                exile: *exile,
                top: *top,
            },
            CoreEffect::FromOutside {
                reveal,
                keep,
                legendary_creature,
                library,
            } => Effect::FromOutside {
                reveal: *reveal,
                keep: *keep,
                legendary_creature: *legendary_creature,
                library: *library,
            },
            CoreEffect::BecomeChosen {
                to,
                color,
                indefinite,
            } => Effect::BecomeChosen {
                to: r(*to),
                color: *color || *indefinite,
                indefinite: *indefinite,
            },
            CoreEffect::ProtectionFromChosen { to } => Effect::ProtectionFromChosen { to: r(*to) },
            CoreEffect::ProtectionOfControllersChoice { to } => {
                Effect::ProtectionOfControllersChoice { to: r(*to) }
            }
            CoreEffect::OfChoice {
                to,
                kind,
                protection,
                in_addition,
            } => Effect::OfChoice {
                to: r(*to),
                kind: self.choice_kind(*kind),
                protection: *protection,
                in_addition: *in_addition,
            },
            CoreEffect::YouMay(inner) => Effect::YouMay(self.sentences(inner)),
            CoreEffect::AnyPlayerMay {
                opponents,
                effects,
                have_you,
            } => Effect::AnyPlayerMay {
                opponents: *opponents,
                inner: self.sentences(effects),
                they: false,
                have_you: *have_you,
            },
            CoreEffect::PlayerMay {
                who,
                effects,
                have_you,
            } => Effect::PlayerMay {
                who: Self::recipient(*who),
                inner: self.sentences(effects),
                have_you: *have_you,
            },
            CoreEffect::PlayerDoes { who, effects } => Effect::PlayerDoes {
                who: Self::recipient(*who),
                inner: self.sentences(effects),
            },
            CoreEffect::IfKicked(inner) => Effect::IfKicked(self.sentences(inner)),
            CoreEffect::KeepMana(inner) => Effect::KeepMana(self.sentences(inner)),
            CoreEffect::KeepRedManaThisTurn => Effect::KeepRedManaThisTurn,
            CoreEffect::SpendRider {
                effects,
                spells,
                ability,
            } => {
                let AbilityDef::Triggered(t) = self.pool.ability(*ability) else {
                    panic!("a mana rider's ability is not triggered");
                };
                Effect::SpendRider {
                    inner: self.sentences(effects),
                    spells: self.filter(spells),
                    then: self.sentences(&t.effects),
                    wording: 0,
                }
            }
            CoreEffect::SpendOnly {
                effects,
                restriction,
            } => Effect::SpendOnly {
                inner: self.sentences(effects),
                restriction: self.mana_restriction(restriction),
            },
            CoreEffect::EachPutsFromGraveyard { who, filter, count } => {
                Effect::EachPutsFromGraveyard {
                    who: Self::recipient(*who),
                    filter: self.filter(filter),
                    count: *count,
                }
            }
            CoreEffect::ForEachMovedController {
                verb,
                filter,
                effects,
            } => Effect::ForEachMovedController {
                verb: *verb,
                filter: self.filter(filter),
                inner: self.sentences(effects),
            },
            CoreEffect::ForEachTargetController(effects) => {
                Effect::ForEachTargetController(self.sentences(effects))
            }
            CoreEffect::RepeatEach { times, effects } => Effect::RepeatEach {
                times: *times,
                inner: self.sentences(effects),
            },
            CoreEffect::ForEachCouldnt(inner) => Effect::ForEachCouldnt {
                opponent: true,
                inner: self.sentences(inner),
            },
            CoreEffect::Instead { .. } => unreachable!("a sentence pair, in `sentences`"),
            CoreEffect::IfTarget {
                n,
                filter,
                then,
                negated,
                ..
            } => Effect::IfTarget(
                if *n == antikythera_core::card::IF_TRIGGER_OBJ {
                    crate::ast::IT_TRIGGER
                } else {
                    usize::from(*n)
                },
                self.filter(filter),
                self.sentences(then),
                crate::ast::TargetCheck {
                    negated: *negated,
                    ..crate::ast::TargetCheck::default()
                },
            ),
            CoreEffect::IfCondition(i, inner) => Effect::IfCondition(
                self.static_cond(self.pool.condition(*i)),
                self.sentences(inner),
                crate::ast::IfWording::Lead,
            ),
            CoreEffect::IfYouDo(inner) => Effect::IfYouDo(self.sentences(inner)),
            CoreEffect::IfYouDoOr(c, inner) => Effect::IfYouDoOr(
                self.static_cond(self.pool.condition(*c)),
                self.sentences(inner),
            ),
            CoreEffect::Otherwise(inner) => Effect::Otherwise(self.sentences(inner)),
            CoreEffect::Reflexive(ability) => {
                let AbilityDef::Triggered(t) = self.pool.ability(*ability) else {
                    panic!("reflexive ability is not triggered");
                };
                Effect::WhenYouDo {
                    targets: t.targets.iter().map(|t| self.target(*t)).collect(),
                    effects: self.sentences(&t.effects),
                    discarded: None,
                    when: None,
                    many: false,
                }
            }
            CoreEffect::Waterbend(mana) => Effect::Waterbend(mana.clone()),
            CoreEffect::Pay {
                mana,
                life,
                any_times,
                life_count,
                max_times,
            } => Effect::Pay {
                mana: mana.clone(),
                life: *life,
                any_times: *any_times,
                life_count: *life_count,
                max_times: *max_times,
            },
            CoreEffect::UnlessYou { act, effects } => Effect::UnlessYou {
                act: Box::new(
                    act.first()
                        .map_or(Effect::ExileAllGraveyards, |e| self.effect(e)),
                ),
                effect: Box::new(
                    effects
                        .first()
                        .map_or(Effect::ExileAllGraveyards, |e| self.effect(e)),
                ),
            },
            CoreEffect::UnlessPaysCost {
                payer,
                alts,
                effects,
            } => Effect::UnlessPaysCost {
                payer: Self::recipient(*payer),
                alts: alts
                    .iter()
                    .map(|a| crate::ast::WardAlt {
                        cost: self.cost(&a.cost),
                        life: a.life_count,
                        poison: a.poison,
                        you: false,
                    })
                    .collect(),
                effect: Box::new(
                    effects
                        .first()
                        .map_or(Effect::ExileAllGraveyards, |e| self.effect(e)),
                ),
            },
            CoreEffect::MayOr { who, sacrifice, .. } => Effect::MayOr {
                who: Self::recipient(*who),
                sacrifice: sacrifice
                    .as_ref()
                    .map_or_else(Filter::default, |f| self.filter(f)),
                sacrifice_first: false,
            },
            CoreEffect::UnlessSacrifices {
                payer,
                filter,
                or_discard,
                or_life,
                effects,
            } => Effect::UnlessSacrifices {
                payer: Self::recipient(*payer),
                filter: self.filter(filter),
                or_discard: *or_discard,
                or_life: *or_life,
                discard_first: false,
                effect: Box::new(
                    effects
                        .first()
                        .map_or(Effect::ExileAllGraveyards, |e| self.effect(e)),
                ),
            },
            CoreEffect::UnlessPays {
                payer,
                mana,
                life,
                discard,
                waterbend,
                discard_random,
                both,
                effects,
            } => Effect::UnlessPays {
                payer: Self::recipient(*payer),
                mana: mana.clone(),
                life: *life,
                discard: *discard,
                waterbend: *waterbend,
                discard_random: *discard_random,
                both: *both,
                energy: 0,
                x: antikythera_core::card::Num::X,
                effect: Box::new(
                    effects
                        .first()
                        .map_or(Effect::ExileAllGraveyards, |e| self.effect(e)),
                ),
            },
            // "unless you pay {1} for each other creature you control".
            CoreEffect::WithX { n, then } => {
                let mut e = then
                    .first()
                    .map_or(Effect::ExileAllGraveyards, |e| self.effect(e));
                if let Effect::UnlessPays { x, .. } = &mut e {
                    *x = *n;
                }
                e
            }
            CoreEffect::SetBasePtVar { to, n } => Effect::SetBasePtVar { to: r(*to), n: *n },
            CoreEffect::SetBaseToughness { to, n } => Effect::SetBaseToughness {
                to: r(*to),
                n: *n,
            },
            CoreEffect::SetBasePower { to, n } => Effect::SetBasePower {
                to: r(*to),
                n: *n,
                becomes: matches!(n, antikythera_core::card::Num::Count(_)),
            },
            CoreEffect::SetBasePt {
                to,
                power,
                toughness,
            } => Effect::SetBasePt {
                to: r(*to),
                power: *power,
                toughness: *toughness,
            },
            CoreEffect::Delayed {
                ability,
                about,
                this_turn,
                watch_source,
            } => {
                let AbilityDef::Triggered(t) = self.pool.ability(*ability) else {
                    panic!("delayed ability is not triggered");
                };
                // "When Merieke Ri Berit leaves the battlefield or becomes
                // untapped".
                let or_untapped = *watch_source
                    && matches!(&t.trigger, TriggerSpec::Either(pair)
                        if matches!(pair.1, TriggerSpec::BecomesUntapped(_)));
                Effect::Delayed {
                    about: r(*about),
                    trigger: if or_untapped {
                        Trigger::Leaves(crate::ast::TriggerObj::This)
                    } else {
                        self.trigger(&t.trigger)
                    },
                    effects: self.sentences(&t.effects),
                    trigger_first: *this_turn,
                    this_turn: *this_turn,
                    it: false,
                    dies_word: if or_untapped {
                        crate::ast::DiesWord::SourceOrUntapped
                    } else if *watch_source && *this_turn {
                        crate::ast::DiesWord::Source
                    } else {
                        crate::ast::DiesWord::That
                    },
                    closed: false,
                    own_targets: None,
                }
            }
            CoreEffect::CreateReplacement(rep) => Effect::CreateReplacement(self.replacement(rep)),
            CoreEffect::CreateReplacementNext(rep) => {
                Effect::CreateReplacementNext(self.replacement(rep))
            }
            CoreEffect::Rule(k) => Effect::Rule(*k),
            CoreEffect::DamageUnpreventable => Effect::DamageUnpreventable,
            CoreEffect::ExcessToController => Effect::ExcessToController,
            CoreEffect::PlayerRule { who, kind } => Effect::PlayerRule {
                who: Self::recipient(*who),
                kind: *kind,
            },
            CoreEffect::OneMoreSpell => Effect::OneMoreSpell,
            CoreEffect::CastBan { who, spells, until } => Effect::CastBan {
                who: Self::recipient(*who),
                filter: self.filter(spells),
                until: *until,
            },
            CoreEffect::AddPoison { count, who } => Effect::AddPoison {
                count: *count,
                who: Self::recipient(*who),
            },
            CoreEffect::AddEnergy { count, who } => Effect::AddEnergy {
                count: *count,
                who: Self::recipient(*who),
            },
            CoreEffect::PayEnergy(n) => Effect::PayEnergy(*n),
            CoreEffect::Proliferate { times } => Effect::Proliferate {
                times: (*times != antikythera_core::card::Num::N(1)).then_some(*times),
                again: false,
            },
            CoreEffect::BecomeStage(_) => {
                unreachable!("a Class's level or a Case's to-solve line, never decompiled")
            }
            CoreEffect::RingTempts => Effect::RingTempts,
            CoreEffect::BecomeMonarch { .. } => Effect::BecomeMonarch,
            CoreEffect::TakeInitiative { .. } => Effect::TakeInitiative,
            CoreEffect::Venture { undercity } => Effect::Venture {
                undercity: *undercity,
            },
            CoreEffect::IncreaseSpeed
            | CoreEffect::UntilYourNextTurn { .. }
            | CoreEffect::PunishEach { .. }
            | CoreEffect::DrawCastOne { .. }
            | CoreEffect::CastCipherCopy
            | CoreEffect::CastParadigmCopy
            | CoreEffect::EpicCopy
            | CoreEffect::RevealPutCreature { .. } => {
                unreachable!("built-in abilities and dungeon rooms only")
            }
            CoreEffect::Ascend => unreachable!("ascend is decompiled as a keyword line"),
            CoreEffect::ExileHaunting => unreachable!("haunt is decompiled as a keyword line"),
            CoreEffect::Champion(_) => unreachable!("champion is decompiled as a keyword line"),
            CoreEffect::Lasting { .. } => unreachable!("a sentence's duration, by `sentences`"),
            CoreEffect::Repeat { .. } => unreachable!("a repeat's sentences, by `sentences`"),
            CoreEffect::RepeatProcessAgain { once } => Effect::RepeatProcess {
                once: *once,
                any_number: false,
            },
            CoreEffect::RepeatProcessWhile(_) => unreachable!("a process's sentences, by `sentences`"),
            CoreEffect::Explore { what, times } => Effect::Explore {
                what: Self::recipient(*what),
                twice: false,
                times: (*times != antikythera_core::card::Num::N(1)).then_some(*times),
            },
            CoreEffect::AddCounterByType {
                to,
                creature,
                other,
            } => Effect::AddCounterByType {
                creature: *creature,
                other: *other,
                to: r(*to),
            },
            CoreEffect::NoPhaseIn => Effect::NoPhaseIn {
                what: Recipient::Those(crate::ast::Those::Them),
            },
            CoreEffect::PhaseOut { what } => Effect::PhaseOut {
                what: Self::recipient(*what),
            },
            CoreEffect::Endure { what, count, .. } => Effect::Endure {
                what: Self::recipient(*what),
                count: *count,
            },
            CoreEffect::Amass { count, token } => Effect::Amass {
                kind: format!("{}s", self.pool.get(*token).name.trim_end_matches(" Army")),
                count: *count,
            },
            CoreEffect::EmpowerJace { count, .. } => Effect::EmpowerJace { count: *count },
            CoreEffect::ClearEcho => Effect::ClearEcho,
            CoreEffect::Manifest => Effect::Manifest,
            CoreEffect::ManifestTop(n) => Effect::ManifestTop(*n),
            CoreEffect::PlayOneExiledWith => Effect::PlayOneExiledWith,
            CoreEffect::ChooseLinked(f) => Effect::ChooseLinked(self.filter(f)),
            CoreEffect::ExileHandOrTarget { who, filter, or } => Effect::ExileHandOrTarget {
                who: r(*who),
                filter: filter.as_ref().map(|f| self.filter(f)),
                or: r(*or),
            },
            CoreEffect::ManifestDread => Effect::ManifestDread,
            // "can't be blocked by creatures of that color" (Sungold
            // Sentinel); otherwise Mondo Gecko's.
            CoreEffect::HexproofFromChosen { to, abilities }
                if matches!(self.pool.ability(abilities[0]), AbilityDef::BlockRule(_)) =>
            {
                Effect::HexproofFromChosenColor {
                    to: r(*to),
                    unblockable: true,
                }
            }
            CoreEffect::ManifestOneOfTopTwo => Effect::ManifestOneOfTopTwo,
            CoreEffect::HexproofFromChosen { to, .. } => Effect::ColorOfChoiceHexproof { to: r(*to) },
            CoreEffect::ProtectionFromTypeOfChoice { to, .. } => Effect::OfChoice {
                to: r(*to),
                kind: crate::ast::ChoiceKind::CardType {
                    except: None,
                    look: false,
                    only: Vec::new(),
                },
                protection: true,
                in_addition: false,
            },
            CoreEffect::ManifestDreadTimes { count } => Effect::ManifestDreadTimes(*count),
            CoreEffect::ManifestDreadBy { who } => Effect::ManifestDreadBy { who: r(*who) },
            CoreEffect::ReduceSpeed { who } => Effect::ReduceSpeed { who: r(*who) },
            CoreEffect::Behold(b) => Effect::Behold {
                filter: self.filter(&b.filter),
                n: b.n,
                hand: b.hand,
            },
            CoreEffect::Blight(n) => Effect::Blight(*n),
            CoreEffect::CollectEvidence(n) => Effect::CollectEvidence(*n),
            CoreEffect::Forage => Effect::Forage,
            CoreEffect::BecomeAura => Effect::BecomeAura,
            CoreEffect::CastExiled(_)
            | CoreEffect::SuspendTick
            | CoreEffect::CopySpell
            | CoreEffect::WarpExile
            | CoreEffect::Ripple
            | CoreEffect::Cascade
            | CoreEffect::Exploit
            | CoreEffect::EnterAttacking
            | CoreEffect::CreatedAttack
            | CoreEffect::LoseSubtype { .. }
            | CoreEffect::CreatedBlock { .. }
            | CoreEffect::EnteredBlock { .. }
            | CoreEffect::CreatedAttackOpponent
            | CoreEffect::TokenPtX(_)
            | CoreEffect::EnteredAttack
            | CoreEffect::ReturnTransformed
            | CoreEffect::BecomeSaddled
            // Compiled after a gift's effects (`Mechanic::Gift`) only.
            | CoreEffect::GaveGift => {
                unreachable!("built-in abilities only")
            }
            CoreEffect::Adapt(n) => Effect::Adapt(*n),
            CoreEffect::Bolster(n) => Effect::Bolster(*n),
            CoreEffect::ReduceMaxHandSize { by } => Effect::ReduceMaxHandSize(*by),
            CoreEffect::CreatedPt { power, toughness } => Effect::CreatedPt {
                power: *power,
                toughness: *toughness,
            },
            CoreEffect::Monstrosity(n) => Effect::Monstrosity(*n),
            CoreEffect::Suspect { what, on } => Effect::Suspect {
                what: r(*what),
                on: *on,
            },
            CoreEffect::BlightBy { who, n } => Effect::BlightBy {
                who: r(*who),
                n: *n,
            },
            CoreEffect::Firebend(n) => Effect::Firebend(*n),
            CoreEffect::DoublePt {
                to,
                toughness,
                triple,
            } => Effect::DoublePt {
                to: r(*to),
                toughness: *toughness,
                of: false,
                triple: *triple,
                times: None,
            },
            CoreEffect::DoubleCounters { kind, to } => Effect::DoubleCounters {
                kind: *kind,
                to: r(*to),
            },
            CoreEffect::DoubleLife { who } => Effect::DoubleLife { who: r(*who) },
            CoreEffect::LifeBecomesHalfStarting { who } => {
                Effect::LifeBecomesHalfStarting { who: r(*who) }
            }
            CoreEffect::LifeBecomes { who, to } => Effect::LifeBecomes {
                who: r(*who),
                to: *to,
            },
            CoreEffect::WinGame { who } => Effect::WinGame { who: r(*who) },
            CoreEffect::ChooseExiledPlay { filter } => {
                Effect::ChooseExiledPlay(self.filter(filter))
            }
            CoreEffect::NoMaxHandSize {
                who,
                until_next_turn,
            } => Effect::NoMaxHandSize {
                who: r(*who),
                until_next_turn: *until_next_turn,
            },
            CoreEffect::Earthbend { count, to } => Effect::Earthbend {
                count: *count,
                to: r(*to),
                delayed: false,
            },
            CoreEffect::Populate => Effect::Populate,
            CoreEffect::Harness => Effect::Harness,
            CoreEffect::EndTurn => Effect::EndTurn,
            CoreEffect::Recruit { .. } => Effect::Recruit { you: false },
            CoreEffect::GraveyardToBattlefield {
                filter,
                tapped,
                all_graveyards,
                each_player_not_this_way,
                each_player,
                counters,
            } => Effect::GraveyardToBattlefield {
                filter: self.filter(filter),
                tapped: *tapped,
                counters: *counters,
                all_graveyards: *all_graveyards,
                each: *each_player,
                each_player: *each_player_not_this_way || *each_player,
            },
            CoreEffect::GraveyardToHand {
                filter,
                each_player,
            } => Effect::GraveyardToHand {
                filter: self.filter(filter),
                each_player: *each_player,
            },
            CoreEffect::CloakTop {
                of: CoreRecipient::You,
            } => Effect::CloakTop,
            CoreEffect::CloakTop { of } => Effect::CloakTopOf(r(*of)),
            CoreEffect::Cloak { from } => Effect::Cloak(*from),
            CoreEffect::ExilePile {
                what,
                graveyard_of,
                filter,
                top,
                cloak,
                tapped,
            } => Effect::ExilePile {
                what: what.map(r),
                graveyard_of: graveyard_of.map(|w| {
                    (
                        r(w),
                        filter.as_ref().map(|f| self.filter(f)).unwrap_or_default(),
                    )
                }),
                top: *top,
                cloak: *cloak,
                tapped: *tapped,
            },
            CoreEffect::ExchangeControl { a, b } => Effect::ExchangeControl {
                what: std::iter::once(*a).chain(*b).map(r).collect(),
            },
            CoreEffect::ExchangeLife { with } => Effect::ExchangeLife { with: r(*with) },
            CoreEffect::ExchangeLifePt {
                who,
                with,
                toughness,
            } => Effect::ExchangeLifePt {
                who: r(*who),
                with: r(*with),
                toughness: *toughness,
            },
            CoreEffect::ExchangeLifeBetween { who } => Effect::ExchangeLifeBetween { who: r(*who) },
            CoreEffect::CrossReveal { who } => Effect::CrossReveal { who: r(*who) },
            CoreEffect::OpponentsCastFromHandOnly => Effect::OpponentsCastFromHandOnly,
            CoreEffect::CantAttackThisTurn { who } => Effect::CantAttackThisTurn { who: r(*who) },
            CoreEffect::CantAttackYouThisTurn { who } => {
                Effect::CantAttackYouThisTurn { who: r(*who) }
            }
            CoreEffect::ControlPlayer { who, combat_only } => Effect::ControlPlayer {
                who: r(*who),
                combat_only: *combat_only,
            },
            CoreEffect::GiveControl { of, to, to_owners } => Effect::GiveControl {
                of: r(*of),
                to: r(*to),
                untap: false,
                they_own: *to_owners,
            },
            CoreEffect::Airbend { what } => Effect::Airbend {
                what: vec![r(*what)],
            },
            CoreEffect::Incubate { count, times, .. } => Effect::Incubate {
                count: *count,
                you: false,
                times: *times,
            },
            CoreEffect::Hideaway { count } => Effect::DigFaceDown {
                count: *count,
                then: false,
                them: true,
                any_order: false,
            },
            CoreEffect::Fabricate { .. } | CoreEffect::BecomeRenowned => {
                unreachable!("decompiled as a keyword line")
            }
            CoreEffect::ExileTop { who, count, face } => Effect::ExileTop {
                count: *count,
                who: match who {
                    CoreRecipient::You => None,
                    w => Some(Self::recipient(*w)),
                },
                face: *face,
                of: false,
                their: false,
            },
            CoreEffect::Discover(antikythera_core::card::Num::ThatMuch) => Effect::DiscoverAgain,
            CoreEffect::Discover(n) => Effect::Discover(*n),
            CoreEffect::Soulbond { triggering } => Effect::Soulbond {
                triggering: *triggering,
            },
            CoreEffect::MoveSourceCounters { to } => Effect::MoveSourceCounters {
                to: Self::recipient(*to),
            },
            CoreEffect::CumulativeUpkeep(c) => Effect::CumulativeUpkeep(c.clone()),
            CoreEffect::CumulativeUpkeepCost(c) => Effect::CumulativeUpkeepCost(Box::new(self.cost(c))),
            CoreEffect::CumulativeUpkeepDo(es) => Effect::CumulativeUpkeepDo(self.sentences(es)),
            CoreEffect::BecomePrepared { what, on } => Effect::BecomePrepared {
                what: r(*what),
                on: *on,
            },
            CoreEffect::BecomePlotted { what } => Effect::BecomePlotted { what: r(*what) },
            CoreEffect::PlotOnResolve { what } => Effect::PlotOnResolve { what: r(*what) },
            CoreEffect::ExileWithCounter {
                what,
                kind,
                on_resolve,
            } => Effect::ExileWithCounter {
                what: r(*what),
                kind: *kind,
                on_resolve: *on_resolve,
            },
            CoreEffect::Door { what, own, lock } => Effect::Door {
                what: r(*what),
                own: *own,
                lock: *lock,
            },
            CoreEffect::BecomeSaddledTarget { what } => {
                Effect::BecomeSaddledTarget { what: r(*what) }
            }
            CoreEffect::ConniveN { what, n } => Effect::ConniveN {
                what: Self::recipient(*what),
                n: *n,
            },
            CoreEffect::Connive { what } => Effect::Connive {
                what: Self::recipient(*what),
            },
            CoreEffect::LookAtTop { count, who, looker } => Effect::LookAtTop {
                count: *count,
                of: match r(*who) {
                    Recipient::You => None,
                    w => Some(w),
                },
                by: match r(*looker) {
                    Recipient::You => None,
                    w => Some(w),
                },
                only: false,
            },
            CoreEffect::RevealTop { who, look } => Effect::RevealTop {
                who: match r(*who) {
                    Recipient::You => None,
                    w => Some(w),
                },
                look: *look,
                of: false,
            },
            CoreEffect::Piles {
                count,
                reveal,
                face_down,
                separator,
                opponent_chooses,
                form,
            } => Effect::Piles {
                count: *count,
                reveal: *reveal,
                face_down: *face_down,
                separator: separator.map(r),
                opponent_chooses: *opponent_chooses,
                the_piles: false,
                form: *form,
            },
            CoreEffect::DigSplit {
                count,
                of,
                reveal,
                opponent,
                piles,
                rest,
                alternate,
            } => Effect::DigSplit {
                alternate: *alternate,
                count: *count,
                of: match r(*of) {
                    Recipient::You => None,
                    w => Some(w),
                },
                reveal: *reveal,
                opponent: *opponent,
                piles: piles.clone(),
                rest: *rest,
                then: false,
            },
            CoreEffect::ShuffleLibrary { who } => Effect::Shuffle {
                who: r(*who),
                library: false,
                have: false,
                rest: false,
            },
            CoreEffect::MoveCounters {
                from,
                to,
                kind,
                count,
            } => Effect::MoveCounters {
                from: r(*from),
                to: r(*to),
                kind: *kind,
                count: *count,
                moved: false,
            },
            CoreEffect::ExileUntilTotal { who, total } => Effect::ExileUntilTotal {
                that_player: false,
                who: match who {
                    CoreRecipient::You => None,
                    w => Some(Self::recipient(*w)),
                },
                total: *total,
            },
            CoreEffect::CastAmong {
                exiled,
                discarded,
                graveyard,
                count,
                filter,
                mv,
                below,
                cost,
            } => Effect::CastAmong {
                words: if *graveyard {
                    crate::ast::AmongWords::YourGraveyard
                } else if *exiled {
                    crate::ast::AmongWords::TheExiled
                } else if *discarded {
                    crate::ast::AmongWords::DiscardedCard
                } else {
                    crate::ast::AmongWords::ThatCard
                },
                count: *count,
                filter: filter.as_ref().map(|f| self.filter(f)),
                mv: *mv,
                below: *below,
                cost: *cost,
            },
            CoreEffect::ExileUntilCard { who, filter } => Effect::ExileUntilCard {
                who: match who {
                    CoreRecipient::You => None,
                    w => Some(Self::recipient(*w)),
                },
                filter: self.filter(filter),
            },
            CoreEffect::MayCastThisFromExile => Effect::MayCastThisFromExile,
            CoreEffect::MayPlayCard {
                until: antikythera_core::card::PlayUntil::ThisTurn,
                cast: true,
                free,
                what: Some(CoreRecipient::ExiledThisWay),
                one: false,
                ..
            } => Effect::MayCastExiled {
                those: false,
                the_exiled: false,
                lesser: false,
                among: false,
                them: false,
                free: *free,
                play: false,
                until: antikythera_core::card::PlayUntil::ThisTurn,
                owner: false,
                joined: false,
                players: false,
                rider: None,
                spells: None,
                one: false,
            },
            CoreEffect::MayPlayCard {
                until,
                cast,
                what: Some(CoreRecipient::ExiledThisWay),
                spells,
                one: true,
                ..
            } => Effect::MayCastExiled {
                those: spells.is_none(),
                the_exiled: false,
                lesser: false,
                among: spells.is_some(),
                them: false,
                free: false,
                play: !*cast,
                until: *until,
                owner: false,
                joined: false,
                players: false,
                rider: None,
                spells: spells.as_deref().map(|f| self.filter(f)),
                one: true,
            },
            CoreEffect::MayPlayCard {
                until,
                cast,
                free: false,
                what: Some(w),
                adventure,
                rider,
                owner,
                more_opponents,
                ..
            } => Effect::MayPlayTarget {
                what: r(*w),
                until: *until,
                cast: *cast,
                adventure: *adventure,
                owner: *owner,
                remains: false,
                rider: ast_rider(*rider, *more_opponents),
            },
            CoreEffect::MayPlayCard {
                until,
                cast,
                free,
                rider,
                owner,
                more_opponents,
                ..
            } => Effect::MayPlayCard {
                until: *until,
                cast: *cast,
                free: *free,
                first: false,
                it: false,
                from_exile: false,
                remains: false,
                owner: *owner,
                exiled: false,
                nonland: false,
                eot: false,
                rider: ast_rider(*rider, *more_opponents),
            },
            CoreEffect::RevealUntil { who, filter, count } => Effect::RevealUntil {
                who: match r(*who) {
                    Recipient::You => None,
                    w => Some(w),
                },
                filter: self.filter(filter),
                passive: false,
                the_player: false,
                count: *count,
            },
            CoreEffect::IfCard {
                filter,
                negated,
                shares_type,
                revealed,
                then,
            } => Effect::IfCard {
                exiled: false,
                filter: self.filter(filter),
                negated: *negated,
                card: true,
                that: false,
                shares_type: *shares_type,
                revealed: *revealed,
                after: false,
                token: false,
                then: self.sentences(then),
            },
            CoreEffect::RevealCard => Effect::RevealIt { that: false },
            CoreEffect::DrawReveal => Effect::DrawReveal,
            CoreEffect::PutCard { what, to, random } => Effect::PutCard {
                random: *random,
                rest: None,
                attacking: false,
                what: match what {
                    antikythera_core::card::CardSet::It => crate::ast::CardWords::It,
                    antikythera_core::card::CardSet::Revealed => crate::ast::CardWords::AllRevealed,
                    antikythera_core::card::CardSet::OtherRevealed => crate::ast::CardWords::OtherRevealed,
                    antikythera_core::card::CardSet::ItUnlessCast => {
                        crate::ast::CardWords::ExiledUnlessCast
                    }
                    antikythera_core::card::CardSet::RestOfExiled => crate::ast::CardWords::RestOfExiled,
                },
                to: *to,
                who: None,
                that_player: false,
                their: false,
            },
            CoreEffect::ExilePlayable {
                count,
                until,
                choose,
                from,
                face_down,
                cond,
                rider,
                by,
                cast_only,
                dig,
                dig_graveyard,
            } => Effect::ExilePlayable {
                count: *count,
                until: *until,
                first: *until != antikythera_core::card::PlayUntil::YourNextEndStep,
                it: false,
                choose: *choose,
                choose_one: false,
                choose_then: false,
                from: from.map(Self::recipient),
                possessive: false,
                this_way: false,
                remains: false,
                face_down: *face_down,
                look_first: false,
                look_those: false,
                look_then: false,
                cond: cond.map(|c| self.static_cond(self.pool.condition(c))),
                rider: ast_rider(*rider, false),
                alt: None,
                by: by.map(Self::recipient),
                spells: *cast_only,
                this_creature: false,
                equal: false,
                dig: *dig,
                dig_graveyard: *dig_graveyard,
            },
            CoreEffect::Dig {
                count,
                filter,
                optional,
                all,
                rest_graveyard,
                take,
                take_num,
                total_mv,
                also,
                also2,
                random,
                top,
                onto,
                shuffle,
                at_random,
                split,
                until,
                field,
                second,
                exile_plot,
                rest_hand,
                rest_exile,
                onto_counters,
                else_hand,
                exile,
                cast,
                cloak,
                graveyard,
                per,
            } => Effect::Dig {
                per: *per,
                exile_plot: *exile_plot,
                rest_hand: *rest_hand,
                rest_exile: *rest_exile,
                onto_counters: *onto_counters,
                else_hand: *else_hand,
                exile: *exile,
                cast: *cast,
                cloak: *cloak,
                graveyard: *graveyard,
                transform: false,
                joined: false,
                second: second.as_ref().map(|s| Box::new((self.filter(&s.0), s.1))),
                field: field.map(|fd| {
                    Box::new(crate::ast::DigField {
                        cond: fd.cond.map(|c| self.static_cond(self.pool.condition(c))),
                        max_mv: fd.max_mv.map(u32::from),
                        haste: fd.haste,
                    })
                }),
                take_num: *take_num,
                total_mv: *total_mv,
                until: *until,
                shuffle: *shuffle,
                at_random: *at_random,
                split: split
                    .as_ref()
                    .map(|f| (self.filter(f), crate::ast::Filter::default())),
                among: false,
                alt: None,
                count: *count,
                filter: filter.as_ref().map(|f| self.filter(f)),
                optional: *optional,
                all: *all,
                rest_graveyard: *rest_graveyard,
                reveal_top: false,
                revealing: (*optional && onto.is_none()) || field.is_some(),
                take: *take,
                also: also.as_ref().map(|f| self.filter(f)),
                also2: also2.as_ref().map(|f| self.filter(f)),
                random: *random,
                then: false,
                top: *top,
                onto: *onto,
                that_card: false,
                short: false,
                reword: false,
                rest_revealed: false,
            },
            CoreEffect::Modes(modes) => match self.modal_two(modes) {
                Some(singles) => Effect::ModesTwo(singles),
                None => Effect::Modes(modes.iter().map(|m| self.mode(m)).collect()),
            },
            CoreEffect::GrantAbility { ability, to } => Effect::GrantAbility {
                ability: Box::new(self.ability(self.pool.ability(*ability))),
                to: Self::recipient(*to),
            },
            CoreEffect::ReturnChosen { filter, count, who } => {
                let mut f = self.filter(filter);
                f.who = Some(antikythera_core::card::Who::You);
                Effect::ReturnChosen {
                    count: *count,
                    filter: f,
                    who: (*who != CoreRecipient::You).then(|| Self::recipient(*who)),
                }
            }
            CoreEffect::CantBeRegenerated { to } => Effect::CantBeRegenerated {
                to: Self::recipient(*to),
            },
            CoreEffect::SkipNext { who, what } => Effect::SkipNext {
                who: r(*who),
                what: *what,
                bare: false,
            },
            CoreEffect::AssignsNoCombatDamage { to } => Effect::AssignsNoCombatDamage {
                to: Self::recipient(*to),
            },
            CoreEffect::ExtraTurns { who, n, no_powerup } => Effect::ExtraTurns {
                who: r(*who),
                n: *n,
                no_powerup: *no_powerup,
            },
            CoreEffect::AddedCombatAttackers(f) => Effect::AddedCombatAttackers(self.filter(f)),
            CoreEffect::ExtraSteps {
                step,
                n,
                after_phase,
            } => Effect::ExtraSteps {
                step: *step,
                n: *n,
                after_phase: *after_phase,
                who: None,
            },
            CoreEffect::AdditionalPhases { combats, main } => Effect::AdditionalPhases {
                combats: *combats,
                main: *main,
                leading: true,
                main_phase: *main,
            },
            CoreEffect::SkipNextUntap { to } => Effect::SkipNextUntap {
                to: Self::recipient(*to),
                steps: false,
            },
            CoreEffect::Exert => Effect::SkipNextUntap {
                to: Recipient::Source,
                steps: false,
            },
            CoreEffect::BlocksIfAble { blocker, attacker } => Effect::BlocksIfAble {
                blocker: Self::recipient(*blocker),
                attacker: Self::recipient(*attacker),
            },
            CoreEffect::CantBlockThis { blocker, attacker } => Effect::CantBlockThis {
                blocker: Self::recipient(*blocker),
                attacker: Self::recipient(*attacker),
            },
            CoreEffect::GrantFlashback {
                to,
                harmonize,
                free,
                embalm,
            } => Effect::GrantFlashback {
                to: Self::recipient(*to),
                that_card: false,
                harmonize: *harmonize,
                free: *free,
                embalm: *embalm,
            },
            CoreEffect::GrantGraveyardCast(f) => Effect::GrantGraveyardCast(self.filter(f)),
            CoreEffect::GrantFlashbackAll(f) => Effect::GrantFlashbackAll(self.filter(f)),
            CoreEffect::GraveCastTurn { cards, rider } => Effect::GraveCastTurn {
                cards: self.filter(cards),
                subtype: rider
                    .subtype
                    .map(|s| self.pool.subtype_name(s).to_string()),
                rider: antikythera_core::card::GraveRider {
                    subtype: None,
                    ..(**rider).clone()
                },
            },
            CoreEffect::LoyaltyAnyTime(f) => Effect::LoyaltyAnyTime(self.filter(f)),
            CoreEffect::LoyaltyTwice(f) => Effect::LoyaltyTwice(self.filter(f)),
            CoreEffect::LoyaltyAgain => Effect::LoyaltyAgain,
            CoreEffect::TopPermission(t) if t.face_down => Effect::LookFaceDownThisTurn,
            CoreEffect::TopPermission(t) => {
                Effect::TopPermission(Box::new(crate::ast::TopPlayAst {
                    lands: t.lands,
                    spells: t.spells.as_ref().map(|f| self.filter(f)),
                    more: crate::ast::TopMore {
                        look: t.look,
                        life: t.life,
                        ..Default::default()
                    },
                }))
            }
            CoreEffect::SwitchPt { to } => Effect::SwitchPt {
                to: Self::recipient(*to),
            },
            CoreEffect::LoseLandTypes { to } => Effect::LosesLandTypes {
                to: Self::recipient(*to),
                abilities: false,
                has: None,
            },
            CoreEffect::CreatureTypes { to, all } => Effect::CreatureTypes {
                to: Self::recipient(*to),
                all: *all,
            },
            CoreEffect::PutFromHand { filter, tapped } => Effect::PutFromHand {
                filter: self.filter(filter),
                tapped: *tapped,
                also: None,
                attacking: false,
                blocking: false,
            },
            CoreEffect::IfThisWay { cond, then } => {
                Effect::IfThisWay(self.this_way_cond(cond), self.sentences(then))
            }
            CoreEffect::IfExcessDamage(then) => Effect::IfExcessDamage(self.sentences(then), false),
            // The amount a delayed ability adds, fixed as it is created
            // (Mana Sculpt): its count isn't kept, so `that much`.
            CoreEffect::FixAmount { then, .. } => self.effect(&then[0]),
            CoreEffect::IfAny { conds, then } => Effect::Either {
                conds: conds
                    .iter()
                    .map(|c| match c {
                        antikythera_core::card::EffectCond::Target { n, filter } => Effect::IfTarget(
                            usize::from(*n),
                            self.filter(filter),
                            Vec::new(),
                            crate::ast::TargetCheck {
                                tense: crate::ast::TargetTense::ThatIs,
                                ..crate::ast::TargetCheck::default()
                            },
                        ),
                        antikythera_core::card::EffectCond::Static(i) => Effect::IfCondition(
                            self.static_cond(self.pool.condition(*i)),
                            Vec::new(),
                            crate::ast::IfWording::Lead,
                        ),
                        antikythera_core::card::EffectCond::ThisWay(c) => {
                            Effect::IfThisWay(self.this_way_cond(c), Vec::new())
                        }
                        antikythera_core::card::EffectCond::Did => Effect::IfYouDo(Vec::new()),
                        antikythera_core::card::EffectCond::Kicked => {
                            unreachable!("`either` compiles no kicker check")
                        }
                    })
                    .collect(),
                then: self.sentences(then),
                same: false,
            },
            CoreEffect::ChooseAct {
                act: antikythera_core::card::ChooseAct::DiscardedToExile,
                ..
            } => Effect::ExileDiscardedIt,
            CoreEffect::ChooseAct {
                act,
                filter,
                count,
                up_to,
            } => Effect::ChooseAct {
                act: *act,
                count: *count,
                up_to: *up_to,
                filter: self.filter(filter),
                among_them: false,
                among_those: false,
                this_way: false,
                returns: false,
                by: None,
            },
            CoreEffect::OneOf(options) => {
                // "gains your choice of lifelink or indestructible".
                let granted: Option<Vec<_>> = options
                    .iter()
                    .map(|o| match o {
                        CoreEffect::Grant { keywords: k, to } if keywords(*k).len() == 1 => {
                            Some((keywords(*k)[0], *to))
                        }
                        _ => None,
                    })
                    .collect();
                match granted {
                    Some(g) if !g.is_empty() && g.iter().all(|(_, t)| *t == g[0].1) => {
                        Effect::GrantChoice {
                            to: r(g[0].1),
                            keywords: g.iter().map(|(k, _)| *k).collect(),
                        }
                    }
                    _ => Effect::OneOf(options.iter().map(|o| self.effect(o)).collect()),
                }
            }
            CoreEffect::DiscardUnless { who, count, filter } => Effect::DiscardUnless {
                who: Some(r(*who)),
                count: *count,
                filter: self.filter(filter),
            },
            CoreEffect::DiscardAll { who, filter, one } => Effect::DiscardAll {
                who: Some(r(*who)),
                filter: filter.as_ref().map(|f| self.filter(f)),
                all_cards: false,
                one: *one,
            },
        }
    }

    fn this_way_cond(&self, c: &antikythera_core::card::ThisWayCond) -> crate::ast::ThisWayCond {
        use antikythera_core::card::ThisWay;
        crate::ast::ThisWayCond {
            verb: c.verb,
            filter: c.filter.as_ref().map(|f| self.filter(f)),
            card: matches!(
                c.verb,
                ThisWay::Discarded | ThisWay::Milled | ThisWay::PutInHand
            ),
            negated: c.negated,
            wording: if c.at_least > 1 && c.verb == ThisWay::PutInHand && c.filter.is_none() {
                crate::ast::ThisWayWording::DrewAtLeast(c.at_least)
            } else if c.at_least > 1 {
                crate::ast::ThisWayWording::YouAtLeast {
                    n: c.at_least,
                    late: false,
                }
            } else if c.shared_type {
                crate::ast::ThisWayWording::TwoShareType
            } else if c.shared_color {
                crate::ast::ThisWayWording::TwoShareColor
            } else if c.by_you {
                crate::ast::ThisWayWording::You
            } else {
                crate::ast::ThisWayWording::Was
            },
        }
    }

    fn trigger_obj(&self, o: &CoreTriggerObj) -> TriggerObj {
        match o {
            CoreTriggerObj::This => TriggerObj::This,
            CoreTriggerObj::Filter(f) => TriggerObj::Filter(self.filter(f)),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per trigger kind
    fn trigger(&self, t: &TriggerSpec) -> Trigger {
        match t {
            TriggerSpec::Enters(o) => Trigger::Enters(self.trigger_obj(o)),
            TriggerSpec::Dies(o) => Trigger::Dies(self.trigger_obj(o)),
            TriggerSpec::BeginningOfStep { step, whose } => Trigger::BeginningOfStep {
                step: *step,
                whose: *whose,
            },
            TriggerSpec::AttachedControllersStep(step) => Trigger::AttachedStep(*step),
            TriggerSpec::ChosenPlayersStep(step) => Trigger::ChosenStep(*step),
            TriggerSpec::TheirNextStep(step) => Trigger::TheirNextStep(*step),
            TriggerSpec::ThatExtraTurnStep(step) => Trigger::ThatTurnsStep(*step),
            TriggerSpec::State(i) => Trigger::State(self.static_cond(self.pool.condition(*i))),
            TriggerSpec::Attacks(o) => Trigger::Attacks(self.trigger_obj(o)),
            TriggerSpec::AttacksFirstTime(o) => Trigger::AttacksFirstTime(self.trigger_obj(o)),
            TriggerSpec::AttacksBattle(o) => Trigger::AttacksBattle(self.trigger_obj(o)),
            TriggerSpec::AttacksOpponent(o) => Trigger::AttacksOpponent(self.trigger_obj(o)),
            TriggerSpec::UnlocksDoor { .. } => Trigger::UnlocksDoor,
            TriggerSpec::BecomesStage(k) => Trigger::BecomesLevel(k + 1),
            TriggerSpec::Chapter(mask) => {
                Trigger::Chapter((1..=15u8).filter(|n| mask & (1 << n) != 0).collect())
            }
            TriggerSpec::FullyUnlocks { .. } => Trigger::FullyUnlocks,
            TriggerSpec::DealsCombatDamageToPlayerOrBattle(o) => {
                Trigger::DealsCombatDamageToPlayerOrBattle(self.trigger_obj(o))
            }
            TriggerSpec::DealsCombatDamageToPlayerOrPlaneswalker(o) => {
                Trigger::DealsCombatDamageToPlayerOrPlaneswalker(self.trigger_obj(o))
            }
            TriggerSpec::AttacksAlone(o) => Trigger::AttacksAlone(self.trigger_obj(o)),
            TriggerSpec::AttacksPlayerAlone(o) => Trigger::AttacksPlayerAlone(self.trigger_obj(o)),
            TriggerSpec::PlayerAttacksWith { whose, min } => Trigger::PlayerAttacksWith {
                whose: *whose,
                min: *min,
            },
            TriggerSpec::AttacksWithPower(power) => Trigger::AttacksWithPower {
                power: *power,
                first: false,
            },
            TriggerSpec::AttacksWith { this, min } => Trigger::AttacksWith {
                this: *this,
                min: *min,
            },
            TriggerSpec::AttacksUnblocked(o) => Trigger::AttacksUnblocked(self.trigger_obj(o)),
            TriggerSpec::BecomesBlocked(o) => Trigger::BecomesBlocked(self.trigger_obj(o)),
            TriggerSpec::BlocksOrBlocked(o) => Trigger::BlocksOrBlocked(self.trigger_obj(o)),
            TriggerSpec::AttacksOrBlocks(o) => Trigger::AttacksOrBlocks(self.trigger_obj(o)),
            TriggerSpec::Leaves(o) => Trigger::Leaves(self.trigger_obj(o)),
            TriggerSpec::LeavesWithoutDying(o) => Trigger::LeavesWithoutDying(self.trigger_obj(o)),
            TriggerSpec::ExiledWhileCrafting => Trigger::ExiledWhileCrafting,
            TriggerSpec::ReturnedToHand(o) => Trigger::ReturnedToHand(self.trigger_obj(o)),
            TriggerSpec::DiesOrExiled(o) => Trigger::DiesOrExiled(self.trigger_obj(o), false),
            TriggerSpec::Blocks(o) => Trigger::Blocks(self.trigger_obj(o)),
            TriggerSpec::BlocksMany(o, n) => Trigger::BlocksMany(self.trigger_obj(o), *n),
            TriggerSpec::CreaturesBlock => Trigger::CreaturesBlock,
            TriggerSpec::BlockPair {
                what,
                other,
                blocks,
                blocked,
                any,
            } => Trigger::BlockPair {
                obj: self.trigger_obj(what),
                other: Box::new(self.filter(other)),
                blocks: *blocks,
                blocked: *blocked,
                any: *any,
                other_first: false,
            },
            TriggerSpec::DealsCombatDamageToPlayer(o) => {
                Trigger::DealsCombatDamageToPlayer(self.trigger_obj(o))
            }
            TriggerSpec::GainsLife { whose } => Trigger::GainsLife { whose: *whose },
            TriggerSpec::LosesLife { whose } => Trigger::LosesLife { whose: *whose },
            TriggerSpec::LosesLifeFirst { whose } => Trigger::LosesLifeFirst { whose: *whose },
            TriggerSpec::SurveilsFirst { whose } => Trigger::SurveilsFirst { whose: *whose },
            TriggerSpec::GainsLifeFirst { whose } => Trigger::GainsLifeFirst { whose: *whose },
            TriggerSpec::RollsDice { whose } => Trigger::RollsDice { whose: *whose },
            TriggerSpec::RollsNatural { result, .. } => Trigger::RollsNatural { result: *result },
            TriggerSpec::DayNight => Trigger::DayNight,
            TriggerSpec::Sacrificed { what, whose } => Trigger::Sacrificed {
                obj: self.trigger_obj(what),
                whose: *whose,
            },
            TriggerSpec::WinsFlip { whose } => Trigger::WinsFlip { whose: *whose },
            TriggerSpec::CastsSpell {
                whose,
                noncreature,
                instant_or_sorcery,
                or_copy,
            } => Trigger::CastsSpell {
                whose: *whose,
                noncreature: *noncreature,
                instant_or_sorcery: *instant_or_sorcery,
                or_copy: *or_copy,
            },
            TriggerSpec::BecomesTarget(o) => Trigger::BecomesTarget(self.trigger_obj(o)),
            TriggerSpec::TargetedBy {
                what,
                spells,
                whose,
                or_spell,
                spell,
            } => Trigger::TargetedBy {
                obj: self.trigger_obj(what),
                spells: *spells,
                whose: *whose,
                whenever: true,
                or_spell: *or_spell,
                spell: spell.as_ref().map(|f| Box::new(self.filter(f))),
            },
            TriggerSpec::TargetedByOpponent => Trigger::TargetedByOpponent,
            TriggerSpec::TargetedByYourAbility => Trigger::TargetedByYourAbility,
            TriggerSpec::TargetedFirstTime => Trigger::TargetedFirstTime,
            TriggerSpec::TargetedByYouFirstTime => Trigger::TargetedByYouFirstTime,
            TriggerSpec::TurnedFaceUp(o) => Trigger::TurnedFaceUp(self.trigger_obj(o)),
            TriggerSpec::Exploits => Trigger::Exploits,
            TriggerSpec::BecomesPlotted => Trigger::BecomesPlotted,
            TriggerSpec::Foretells => Trigger::Foretells,
            TriggerSpec::Reflexive => {
                unreachable!("a reflexive trigger is decompiled with its effect")
            }
            TriggerSpec::DrawsNth { whose, n, or_next } => Trigger::DrawsNth {
                whose: *whose,
                n: *n,
                in_a_turn: false,
                or_next: *or_next,
            },
            TriggerSpec::BecomesTapped(o) => Trigger::BecomesTapped(self.trigger_obj(o)),
            TriggerSpec::TappedForTeamwork(o) => Trigger::TappedForTeamwork(self.trigger_obj(o)),
            TriggerSpec::TapsForMana { what, whose } => Trigger::TapsForMana {
                what: self.trigger_obj(what),
                whose: *whose,
            },
            TriggerSpec::BecomesAttachedTo(f) => Trigger::BecomesAttachedTo(self.filter(f)),
            TriggerSpec::AuraAttachedTo {
                aura,
                to,
                mv_at_most_aura,
            } => Trigger::AuraAttachedTo {
                aura: Box::new(self.filter(aura)),
                to: Box::new(self.filter(to)),
                mv_at_most_aura: *mv_at_most_aura,
            },
            TriggerSpec::BecomesUntapped(o) => Trigger::BecomesUntapped(self.trigger_obj(o)),
            TriggerSpec::CountersPut { what, kind } => Trigger::CountersPut {
                obj: self.trigger_obj(what),
                kind: *kind,
            },
            TriggerSpec::NthCounterPut { kind, n } => Trigger::NthCounterPut { kind: *kind, n: *n },
            TriggerSpec::LastCounterRemoved { kind } => Trigger::LastCounterRemoved { kind: *kind },
            TriggerSpec::CountersRemoved {
                what,
                kind,
                one_or_more,
            } => Trigger::CountersRemoved {
                obj: self.trigger_obj(what),
                kind: *kind,
                one_or_more: *one_or_more,
            },
            TriggerSpec::YouPutCounters { what, kind } => Trigger::YouPutCounters {
                obj: self.trigger_obj(what),
                kind: *kind,
                many: false,
            },
            TriggerSpec::DealtDamage(o) => Trigger::DealtDamage(self.trigger_obj(o)),
            TriggerSpec::DealtDamageAtLeast(o, n) => {
                Trigger::DealtDamageAtLeast(self.trigger_obj(o), *n)
            }
            TriggerSpec::OpponentDealtAtLeast { this, n } => {
                Trigger::OpponentDealtAtLeast { this: *this, n: *n }
            }
            TriggerSpec::DealsDamageAtLeast(o, n) => {
                Trigger::DealsDamageAtLeast(self.trigger_obj(o), *n)
            }
            TriggerSpec::DiesUnderYourControl => Trigger::DiesUnderYourControl,
            TriggerSpec::DiesToYourGraveyard => Trigger::DiesToYourGraveyard,
            TriggerSpec::DealtCombatDamage(o) => Trigger::DealtCombatDamage(self.trigger_obj(o)),
            TriggerSpec::DealsDamage { what, to, combat } => Trigger::DealsDamage {
                obj: self.trigger_obj(what),
                to: *to,
                combat: *combat,
            },
            TriggerSpec::DealsDamageTo { what, filter } => Trigger::DealsDamageTo {
                obj: self.trigger_obj(what),
                filter: Box::new(self.filter(filter)),
            },
            TriggerSpec::CastsFiltered {
                whose,
                filter,
                from,
            } => Trigger::CastsFiltered {
                whose: *whose,
                filter: self.filter(filter),
                from: *from,
            },
            TriggerSpec::BlockedBy(f) => {
                Trigger::BecomesBlocked(TriggerObj::Filter(self.filter(f)))
            }
            TriggerSpec::Cycles {
                this,
                another,
                or_discard,
            } => Trigger::Cycles {
                this: *this,
                another: *another,
                or_discard: *or_discard,
            },
            TriggerSpec::CastsNth { whose, nth } => Trigger::CastsNth {
                whose: *whose,
                nth: *nth,
            },
            TriggerSpec::EntersBatch(f) => Trigger::EntersBatch(self.filter(f)),
            TriggerSpec::LeavesBatch { filter, dies, .. } => Trigger::LeavesBatch {
                filter: self.filter(filter),
                dies: *dies,
            },
            TriggerSpec::Draws {
                whose,
                except_first,
                enchanted,
                only_first,
            } => Trigger::Draws {
                whose: *whose,
                except_first: *except_first,
                enchanted: *enchanted,
                only_first: *only_first,
            },
            TriggerSpec::DiscardsThis => Trigger::DiscardsThis,
            TriggerSpec::DiscardedByOpponent => Trigger::DiscardedByOpponent,
            TriggerSpec::Discards { whose, filter } => Trigger::Discards {
                whose: *whose,
                filter: self.filter(filter),
            },
            TriggerSpec::LeavesGraveyard(f) => Trigger::LeavesGraveyard(self.filter(f)),
            TriggerSpec::PutIntoGraveyard(f) => Trigger::PutIntoGraveyard(self.filter(f)),
            TriggerSpec::ThisToGraveyard => Trigger::ThisToGraveyard,
            TriggerSpec::PutIntoGraveyardFromBattlefield(f) => {
                Trigger::PutIntoGraveyardFromBattlefield(self.filter(f))
            }
            TriggerSpec::EntersFromGraveyard(f) => Trigger::EntersFromGraveyard(self.filter(f)),
            TriggerSpec::EntersFrom { what, zone, yours } => Trigger::EntersFrom {
                obj: self.trigger_obj(what),
                zone: *zone,
                yours: *yours,
            },
            TriggerSpec::Expends(n) => Trigger::Expends(*n),
            TriggerSpec::CollectsEvidence { .. } => Trigger::CollectsEvidence,
            TriggerSpec::ManifestsDread { .. } => Trigger::ManifestsDread,
            TriggerSpec::GivesGift { .. } => Trigger::GivesGift,
            TriggerSpec::Discovers { .. } => Trigger::Discovers,
            TriggerSpec::SolvesCase { .. } => Trigger::SolvesCase,
            TriggerSpec::Forages { .. } => Trigger::Forages,
            TriggerSpec::FacesDilemma { .. } => Trigger::FacesDilemma,
            TriggerSpec::Searches { whose } => Trigger::Searches { whose: *whose },
            TriggerSpec::PlaysLand { whose, from } => Trigger::PlaysLand {
                whose: *whose,
                from: *from,
                or_cast: false,
                play_card: false,
            },
            TriggerSpec::CastsNotOwned { whose } => Trigger::CastsNotOwned { whose: *whose },
            TriggerSpec::UntapsDuringUntapStep => Trigger::UntapsDuringUntapStep,
            TriggerSpec::PlayerDealtDamage { enchanted, combat } => Trigger::PlayerDealtDamage {
                enchanted: *enchanted,
                combat: *combat,
                passive: false,
            },
            TriggerSpec::CreaturesDealDamage(f) => Trigger::CreaturesDealDamage(self.filter(f)),
            TriggerSpec::CreaturesDealCombatDamage(f) => {
                Trigger::CreaturesDealCombatDamage(self.filter(f))
            }
            TriggerSpec::NoncombatDamageEqualToughness => Trigger::NoncombatDamageEqualToughness,
            TriggerSpec::SingleTargetSpellDamage => Trigger::SingleTargetSpellDamage,
            TriggerSpec::OpponentsCreaturesExcessNoncombat => {
                Trigger::OpponentsCreaturesExcessNoncombat
            }
            TriggerSpec::OpponentsDealtCombatDamage { your_turn } => {
                Trigger::OpponentsDealtCombatDamage {
                    your_turn: *your_turn,
                }
            }
            TriggerSpec::NoncombatDamageToOpponent { yours, batch } => {
                Trigger::NoncombatDamageToOpponent {
                    yours: *yours,
                    batch: *batch,
                }
            }
            TriggerSpec::OpponentDealtDamage => Trigger::OpponentDealtDamage,
            TriggerSpec::OpponentGainsControl => Trigger::OpponentGainsControl,
            TriggerSpec::YouLoseControl(o) => Trigger::LosesControl(self.trigger_obj(o)),
            TriggerSpec::CommitsCrime { your_turn } => Trigger::CommitsCrime {
                your_turn: *your_turn,
            },
            TriggerSpec::CastThis => Trigger::CastThis { or_cycle: false },
            // "at the beginning of your next main phase this turn" (Conduit
            // of Storms): the delayed trigger's `this_turn` says the rest.
            TriggerSpec::Next(inner) if matches!(**inner, TriggerSpec::Either(_)) => {
                self.trigger(inner)
            }
            TriggerSpec::Next(inner) => Trigger::Next(Box::new(self.trigger(inner))),
            TriggerSpec::Batch(inner)
                if let TriggerSpec::YouPutCounters { what, kind } = &**inner =>
            {
                Trigger::YouPutCounters {
                    obj: self.trigger_obj(what),
                    kind: *kind,
                    many: true,
                }
            }
            TriggerSpec::Batch(inner) => Trigger::Batch(Box::new(self.trigger(inner))),
            TriggerSpec::Each(inner) => Trigger::Each(Box::new(self.trigger(inner))),
            TriggerSpec::OnNextTurn(inner) => Trigger::OnNextTurn(Box::new(self.trigger(inner))),
            TriggerSpec::Sacrifices(f) => Trigger::Sacrifices(self.filter(f)),
            TriggerSpec::DiscardsBatch { whose } => Trigger::DiscardsBatch { whose: *whose },
            TriggerSpec::SacrificesBatch(f) => Trigger::SacrificesBatch(self.filter(f)),
            TriggerSpec::AttacksWithOthers {
                filter,
                min,
                another,
            } => Trigger::AttacksWithOthers {
                filter: self.filter(filter),
                min: *min,
                another: *another,
            },
            TriggerSpec::AttacksWithFilter {
                filter,
                player,
                min,
                planeswalkers,
            } => Trigger::AttacksWithFilter {
                filter: self.filter(filter),
                player: *player,
                min: *min,
                planeswalkers: *planeswalkers,
            },
            TriggerSpec::PlayersAttacked { whose, each } => Trigger::PlayersAttacked {
                whose: *whose,
                each: *each,
            },
            TriggerSpec::GainsOrLosesLife { your_turn } => Trigger::GainsOrLosesLife {
                your_turn: *your_turn,
            },
            TriggerSpec::ScriesOrSurveils => Trigger::ScriesOrSurveils,
            TriggerSpec::Scries => Trigger::Scries,
            TriggerSpec::SourceDealsDamage { from, to, combat } => {
                let from = self.filter(from);
                // "a source": no more than a controller and "other".
                let source = from
                    == Filter {
                        who: from.who,
                        relation: from.relation,
                        ..Filter::default()
                    };
                Trigger::SourceDealsDamage {
                    from,
                    source,
                    to: *to,
                    combat: *combat,
                    one_of: false,
                }
            }
            TriggerSpec::YouOrYoursTargeted {
                whose,
                and_or,
                another,
            } => Trigger::YouOrYoursTargeted {
                whose: *whose,
                and_or: *and_or,
                another: *another,
            },
            TriggerSpec::PermanentTransforms { what, into } => Trigger::PermanentTransforms {
                what: self.trigger_obj(what),
                into: into.as_ref().map(|f| Box::new(self.filter(f))),
            },
            TriggerSpec::CountersSpell { whose } => Trigger::CountersSpell { whose: *whose },
            TriggerSpec::YouTargeted { whose, spells } => Trigger::YouTargeted {
                whose: *whose,
                spells: *spells,
            },
            TriggerSpec::ThisToHandFromGraveyard => Trigger::ThisToHandFromGraveyard,
            TriggerSpec::ThisToGraveyardFrom { from, named } => Trigger::ThisToGraveyardFrom {
                from: *from,
                named: *named,
            },
            TriggerSpec::PutIntoGraveyardFrom {
                filter,
                whose,
                from,
            } => Trigger::PutIntoGraveyardFrom {
                filter: self.filter(filter),
                whose: *whose,
                from: *from,
            },
            TriggerSpec::PutIntoExile {
                battlefield,
                graveyard,
                cards,
            } => Trigger::PutIntoExile {
                battlefield: battlefield.as_ref().map(|f| Box::new(self.filter(f))),
                graveyard: graveyard.as_ref().map(|f| Box::new(self.filter(f))),
                cards: *cards,
            },
            TriggerSpec::ThisAttachment { attached } => Trigger::ThisAttachment {
                attached: *attached,
            },
            TriggerSpec::AttacksYou {
                what,
                planeswalkers,
            } => Trigger::AttacksYou {
                obj: self.trigger_obj(what),
                planeswalkers: *planeswalkers,
            },
            TriggerSpec::Acts { action, whose } => Trigger::Acts {
                action: *action,
                whose: *whose,
            },
            TriggerSpec::Explores(o, land) => Trigger::Explores(self.trigger_obj(o), *land),
            TriggerSpec::CrewsOrSaddles(o) => Trigger::CrewsOrSaddles(self.trigger_obj(o)),
            TriggerSpec::Crews(o) => Trigger::Crews(self.trigger_obj(o)),
            TriggerSpec::BecomesSaddled(o) => Trigger::BecomesSaddled(self.trigger_obj(o)),
            TriggerSpec::YouTap(f) => Trigger::YouTap(self.filter(f)),
            TriggerSpec::ActivatesOfSubtype {
                whose,
                sub,
                loyalty,
                planeswalker,
            } => Trigger::ActivatesOf {
                whose: *whose,
                sub: self.pool.subtype_name(*sub).to_string(),
                loyalty: *loyalty,
                planeswalker: *planeswalker,
            },
            TriggerSpec::Activates { whose, kind } => Trigger::Activates {
                whose: *whose,
                kind: *kind,
            },
            TriggerSpec::Transforms => Trigger::Transforms,
            TriggerSpec::AttackTriggersAbility => Trigger::AttackTriggersAbility,
            TriggerSpec::ChosenLeaves => Trigger::ChosenLeaves,
            // "When this creature enters or transforms into ~".
            TriggerSpec::Either(pair)
                if pair.0 == TriggerSpec::Enters(CoreTriggerObj::This)
                    && pair.1 == TriggerSpec::Transforms =>
            {
                Trigger::Or {
                    first: Box::new(self.trigger(&pair.0)),
                    second: Box::new(Trigger::Transforms),
                    whenever: true,
                }
            }
            // "At the beginning of your next main phase" (Mana Sculpt).
            TriggerSpec::Either(pair)
                if matches!(
                    (&pair.0, &pair.1),
                    (
                        TriggerSpec::BeginningOfStep {
                            step: antikythera_core::turn::Step::PrecombatMain,
                            whose: antikythera_core::card::Who::You,
                        },
                        TriggerSpec::BeginningOfStep {
                            step: antikythera_core::turn::Step::PostcombatMain,
                            whose: antikythera_core::card::Who::You,
                        },
                    )
                ) =>
            {
                Trigger::NextMainPhase
            }
            // "At the beginning of each of your main phases" (Frontier
            // Siege): the pair in the other order.
            TriggerSpec::Either(pair)
                if matches!(
                    (&pair.0, &pair.1),
                    (
                        TriggerSpec::BeginningOfStep {
                            step: antikythera_core::turn::Step::PostcombatMain,
                            whose: antikythera_core::card::Who::You,
                        },
                        TriggerSpec::BeginningOfStep {
                            step: antikythera_core::turn::Step::PrecombatMain,
                            whose: antikythera_core::card::Who::You,
                        },
                    )
                ) =>
            {
                Trigger::EachOfYourMain
            }
            // "When you cast or cycle ~".
            TriggerSpec::Either(pair)
                if pair.0 == TriggerSpec::CastThis && pair.1.cycles_this() =>
            {
                Trigger::CastThis { or_cycle: true }
            }
            // "When this creature enters or dies" and kin.
            TriggerSpec::Either(pair)
                if pair.0 == TriggerSpec::Enters(CoreTriggerObj::This)
                    && matches!(
                        pair.1,
                        TriggerSpec::Dies(CoreTriggerObj::This)
                            | TriggerSpec::Leaves(CoreTriggerObj::This)
                            | TriggerSpec::Attacks(CoreTriggerObj::This)
                            | TriggerSpec::TurnedFaceUp(CoreTriggerObj::This)
                            | TriggerSpec::BecomesTapped(CoreTriggerObj::This)
                    ) =>
            {
                Trigger::Or {
                    first: Box::new(self.trigger(&pair.0)),
                    second: Box::new(self.trigger(&pair.1)),
                    whenever: matches!(
                        pair.1,
                        TriggerSpec::Attacks(_) | TriggerSpec::BecomesTapped(_)
                    ),
                }
            }
            // "When enchanted creature becomes tapped or is dealt damage".
            TriggerSpec::Either(pair)
                if matches!(
                    (&pair.0, &pair.1),
                    (TriggerSpec::BecomesTapped(a), TriggerSpec::DealtDamage(b)) if a == b
                ) =>
            {
                Trigger::Or {
                    first: Box::new(self.trigger(&pair.0)),
                    second: Box::new(self.trigger(&pair.1)),
                    whenever: false,
                }
            }
            TriggerSpec::Either(pair) => Trigger::Either(
                Box::new(self.trigger(&pair.0)),
                Box::new(self.trigger(&pair.1)),
            ),
        }
    }

    fn affects(&self, a: &CoreAffects) -> Affects {
        match a {
            CoreAffects::Any => Affects::Any,
            CoreAffects::This => Affects::This,
            CoreAffects::You => Affects::You,
            CoreAffects::Players(w) => Affects::Players(*w),
            CoreAffects::Objects(f) => Affects::Objects(self.filter(f)),
            CoreAffects::YouAnd(f) => Affects::YouAnd(self.filter(f)),
            CoreAffects::OpponentsAnd(f) => Affects::OpponentsAnd(self.filter(f)),
            CoreAffects::Target(i) => Affects::Target(*i),
            CoreAffects::Targets(a, u8::MAX) => Affects::Target(usize::from(*a)),
            CoreAffects::Targets(a, n) => Affects::Targets(usize::from(*a), usize::from(*n)),
            CoreAffects::OtherThanTarget(f, i) => Affects::OtherThanTarget(self.filter(f), *i),
            CoreAffects::Chosen(f) => Affects::Chosen(self.filter(f)),
            CoreAffects::DamagedThisWay => Affects::DamagedThisWay,
            CoreAffects::PermanentsDamagedThisWay => Affects::DamagedByThis,
            CoreAffects::TriggerPlayerAnd => Affects::ThatPlayerAnd,
            CoreAffects::Except(f) => Affects::Except(self.filter(f)),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per replaced event
    fn replacement(&self, r: &ReplacementAbility) -> Replacement {
        Replacement {
            event: match &r.replaces {
                CoreReplaces::Damage { from, to, combat } => Replaces::Damage {
                    from: from.as_ref().map(|f| self.affects(f)),
                    to: self.affects(to),
                    combat: *combat,
                    wording: crate::ast::DamageWording::Dealt,
                },
                CoreReplaces::DamageToAndBy { what, combat } => Replaces::DamageToAndBy {
                    what: self.affects(what),
                    combat: *combat,
                },
                CoreReplaces::GainLife { whose } => Replaces::GainLife { whose: *whose },
                CoreReplaces::GainLifeByOwn => Replaces::GainLifeByOwn,
                CoreReplaces::LoseLife { whose } => Replaces::LoseLife {
                    whose: *whose,
                    your_turn: false,
                },
                CoreReplaces::Draw {
                    whose,
                    library_empty,
                    except_first,
                    target,
                } => Replaces::Draw {
                    whose: *whose,
                    library_empty: *library_empty,
                    except_first: *except_first,
                    target: *target,
                },
                CoreReplaces::DrawMany { whose } => Replaces::DrawMany { whose: *whose },
                CoreReplaces::Mill { whose } => Replaces::Mill { whose: *whose },
                CoreReplaces::Connive { what } => Replaces::Connive {
                    what: self.filter(what),
                },
                CoreReplaces::Explore { what } => Replaces::Explore {
                    what: self.filter(what),
                },
                CoreReplaces::ToGraveyard {
                    whose,
                    from_battlefield,
                    tokens,
                    not_yours,
                    enchanted,
                } => Replaces::ToGraveyard {
                    whose: *whose,
                    from_battlefield: *from_battlefield,
                    tokens: *tokens,
                    not_yours: *not_yours,
                    enchanted: *enchanted,
                },
                CoreReplaces::ThisToGraveyard => Replaces::ThisToGraveyard,
                CoreReplaces::FlipCoins => Replaces::FlipCoins,
                CoreReplaces::Proliferate => Replaces::Proliferate,
                CoreReplaces::BeginExtraTurn => Replaces::BeginExtraTurn,
                CoreReplaces::FilteredToGraveyard { filter } => {
                    Replaces::FilteredToGraveyard(self.filter(filter))
                }
                CoreReplaces::CreateTokens {
                    creature,
                    effect,
                    artifact,
                    you,
                    treasure,
                } => Replaces::CreateTokens {
                    creature: *creature,
                    effect: *effect,
                    artifact: *artifact,
                    you: *you,
                    treasure: *treasure,
                },
                CoreReplaces::PlusCounters { on, you } => Replaces::PlusCounters {
                    on: self.filter(on),
                    you: *you,
                    named: false,
                },
                CoreReplaces::TappedForMana { what } => Replaces::TappedForMana {
                    what: self.filter(what),
                },
                CoreReplaces::AnyCounters { on, by, kind } => Replaces::AnyCounters {
                    kind: *kind,
                    on: self.filter(on),
                    by: *by,
                },
                CoreReplaces::Dies { to } => Replaces::Dies {
                    to: self.affects(to),
                },
                CoreReplaces::Destroy { to } => Replaces::Destroy {
                    to: self.affects(to),
                },
                CoreReplaces::Enters => Replaces::Enters,
                CoreReplaces::OthersEnter { what } => Replaces::OthersEnter {
                    what: self.filter(what),
                    each: true,
                },
                CoreReplaces::EntersUncast { what } => Replaces::EntersUncast(self.filter(what)),
            },
            outcome: r.replacement,
            then: self.sentences(&r.then),
            token: match r.replacement {
                antikythera_core::card::Replacement::PlusToken { token, .. }
                | antikythera_core::card::Replacement::TokensInstead { token } => {
                    Some(self.pool.get(token).name.clone())
                }
                _ => None,
            },
            wording: if r.joined {
                crate::ast::ThenWording::Joined
            } else {
                crate::ast::ThenWording::Sentence
            },
            cond: None,
            may: r.may,
        }
    }

    fn modification(&self, m: &Modification) -> Mod {
        match m {
            Modification::AddAbility(a) => {
                Mod::AddAbility(Box::new(self.ability(self.pool.ability(*a))))
            }
            // `BecomeTypes`: only `Effect::Animate` makes it, never a static
            // ability.
            Modification::BecomeTypes(t) | Modification::AddTypes(t) => Mod::AddTypes(types(*t)),
            Modification::AddLandType(c) => Mod::AddLandType(*c),
            Modification::SetLandType(c) => Mod::SetLandType(*c),
            Modification::ChosenLandType => Mod::ChosenLandType,
            Modification::AddChosenType => Mod::AddChosenType { creature: false },
            Modification::AddSubtype(s) => Mod::AddSubtype(self.pool.subtype_name(*s).to_string()),
            Modification::AddSupertype(s) => Mod::AddSupertype(*s),
            Modification::SetName(n) => Mod::SetName(self.pool.name_text(*n).to_string()),
            Modification::SetCreatureType(s) => {
                Mod::SetSubtype(self.pool.subtype_name(*s).to_string())
            }
            Modification::Control => Mod::Control,
            Modification::AddColors(c) => Mod::AddColors(colors(*c)),
            Modification::SetColors(c) => Mod::SetColors(colors(*c)),
            Modification::ChosenColor => Mod::ChosenColor,
            Modification::ProtectionFromChosen => Mod::ProtectionFromChosen,
            Modification::ProtectionFromChosenParity(_) => Mod::ProtectionFromChosenQuality,
            Modification::ProtectionFromColorsYouControl => Mod::ProtectionFromColorsYouControl,
            Modification::AddKeywords(k) | Modification::ExiledKeywords(k) => {
                Mod::AddKeywords(keywords(*k))
            }
            Modification::RemoveKeywords(k) => Mod::LosesKeywords(keywords(*k)),
            Modification::CantHaveKeywords(k) => Mod::CantHaveKeywords(keywords(*k)),
            Modification::RemoveAllAbilities => Mod::RemoveAllAbilities,
            Modification::RemoveAllButManaAbilities => Mod::RemoveAllButManaAbilities,
            Modification::AllCreatureTypes => Mod::AllCreatureTypes { every: true },
            Modification::OffBattlefieldToo => Mod::OffBattlefieldToo,
            Modification::NoCreatureTypes => Mod::NoCreatureTypes,
            Modification::NoLandTypes => Mod::NoLandTypes,
            Modification::SetTypes(t) => Mod::SetTypes(types(*t)),
            Modification::RemoveTypes(t) => Mod::RemoveTypes(types(*t)),
            // A static ability's is "isn't legendary" (Aeve); the others
            // come from `Effect::TypeChange`, never a static ability.
            Modification::RemoveSupertype(_) => Mod::NotLegendary,
            // Only `Effect::LoseSubtype` makes it, never a static ability.
            Modification::RemoveSubtype(_) => Mod::NoCreatureTypes,
            Modification::SetPt { power, toughness } => Mod::SetPt {
                power: *power,
                toughness: *toughness,
            },
            Modification::ModifyPtPer {
                power, toughness, ..
            }
            | Modification::ModifyPt { power, toughness } => Mod::ModifyPt {
                power: *power,
                toughness: *toughness,
            },
            Modification::SwitchPt => Mod::SwitchPt,
            Modification::AddActivatedOf(from) | Modification::AddNonmanaActivatedOf(from) => {
                Mod::ActivatedOf {
                    from: match &**from {
                        antikythera_core::card::CountExpr::ExiledWith(f) => {
                            crate::ast::CountExpr::ExiledWith(f.as_ref().map(|f| self.filter(f)))
                        }
                        other => self.cda_count(other),
                    },
                    word: crate::ast::GroupWord::All,
                    while_here: false,
                    once: false,
                    except_mana: matches!(m, Modification::AddNonmanaActivatedOf(_)),
                }
            }
            Modification::CdaColors(c) => Mod::CdaColors(colors(*c)),
            Modification::CdaPt {
                count,
                granted: true,
                ..
            } => Mod::BaseCount {
                count: self.cda_count(count),
                each: true,
            },
            Modification::CdaPt {
                count,
                sets,
                plus_toughness,
                ..
            } => Mod::CdaPt {
                count: self.cda_count(count),
                sets: *sets,
                plus_toughness: *plus_toughness,
                noun: false,
            },
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per ability kind
    fn ability(&self, a: &AbilityDef) -> Ability {
        match a {
            AbilityDef::TapForMana(m) => Ability::Mana(vec![*m]),
            AbilityDef::ManaTrigger {
                what,
                effects,
                form,
            } => Ability::Triggered {
                limit: antikythera_core::card::TurnLimit::None,
                trigger: Trigger::TappedForMana(TriggerObj::Filter(self.filter(what)), *form),
                condition: None,
                targets: Vec::new(),
                effects: self.sentences(effects),
                from_graveyard: false,
                from_exile: false,
            },
            AbilityDef::Protection(f) => Ability::Protection(self.filter(f)),
            AbilityDef::Landwalk(f) => Ability::Landwalk(self.filter(f)),
            AbilityDef::HexproofFrom(f) => Ability::HexproofFrom(self.filter(f)),
            AbilityDef::Untargetable(u) => Ability::Untargetable {
                from: self.filter(&u.from),
                spells: u.spells,
                abilities: u.abilities,
                opponents: u.opponents,
            },
            AbilityDef::OpeningHand => Ability::OpeningHand,
            AbilityDef::PlotLess(n) => Ability::PlotLess(*n),
            AbilityDef::DashLess(n) => Ability::DashLess(*n),
            AbilityDef::TargetedLife(n) => Ability::TargetedLife(*n),
            AbilityDef::AttachOnly(f) => Ability::AttachOnly(self.filter(f)),
            AbilityDef::OpeningHandReveal(id) => match self.ability(self.pool.ability(*id)) {
                Ability::Triggered {
                    trigger: crate::ast::Trigger::BeginningOfStep { step, whose },
                    effects,
                    ..
                } => Ability::OpeningHandReveal {
                    step,
                    whose,
                    after: false,
                    effects,
                },
                _ => unreachable!("an opening hand reveal's delayed trigger is a step trigger"),
            },
            AbilityDef::TriggerAgain {
                filter,
                entering,
                battlefield,
                cause,
                suppress,
                condition,
                emblems,
            } => Ability::TriggerAgain {
                emblems: *emblems,
                filter: self.filter(filter),
                entering: entering.as_ref().map(|f| self.filter(f)),
                battlefield: *battlefield,
                cause: *cause,
                suppress: *suppress,
                // A named option's condition is its label's (`Chose`).
                condition: condition
                    .map(|i| self.pool.condition(i))
                    .filter(|c| !matches!(c, StaticCondition::Chose(_)))
                    .map(|c| Box::new(self.static_cond(c))),
            },
            AbilityDef::PlayerStatic {
                kind:
                    antikythera_core::card::PlayerStaticKind::ActivationCost {
                        sources,
                        by,
                        more,
                        min_one,
                        class,
                        activator,
                        per,
                    },
                ..
            } => Ability::ActivationCost {
                per: *per,
                sources: match sources {
                    antikythera_core::card::AbilitySources::Filter(f) => {
                        crate::ast::ActivationSources::Filter(Box::new(
                            self.filter(self.pool.filter(*f)),
                        ))
                    }
                    antikythera_core::card::AbilitySources::Any => {
                        crate::ast::ActivationSources::Any
                    }
                    antikythera_core::card::AbilitySources::ChosenName => {
                        crate::ast::ActivationSources::ChosenName
                    }
                },
                by: *by,
                more: *more,
                min_one: *min_one,
                class: *class,
                activator: *activator,
                pay: false,
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::CantCast { spells },
                ..
            } => Ability::CantBeCast(self.filter(self.pool.filter(*spells))),
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::CantEnterFrom { cards, zones },
                ..
            } => Ability::CantEnterFrom {
                filter: self.filter(self.pool.filter(*cards)),
                zones: *zones,
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::CantCastFrom { spells, zones },
                ..
            } => Ability::CantCastFrom {
                filter: self.filter(self.pool.filter(*spells)),
                zones: *zones,
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::CastLimitOf { players, spells },
                ..
            } => Ability::CastLimitOf {
                players: *players,
                filter: self.filter(self.pool.filter(*spells)),
                additional: false,
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::CantCastBy { players, spells },
                ..
            } => Ability::CantCastBy {
                players: *players,
                filter: self.filter(self.pool.filter(*spells)),
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::UntapLimit { players, n, filter },
                ..
            } => Ability::UntapLimit {
                players: *players,
                n: *n,
                filter: self.filter(self.pool.filter(*filter)),
            },
            AbilityDef::PlayerStatic {
                kind:
                    antikythera_core::card::PlayerStaticKind::ActivateRule {
                        class,
                        of,
                        twice,
                        your_turn,
                        wording,
                    },
                condition,
            } => Ability::ActivateRule {
                class: *class,
                of: of.map(|f| self.filter(self.pool.filter(f))),
                twice: *twice,
                your_turn: *your_turn,
                wording: *wording,
                cond: condition.map(|c| self.static_cond(self.pool.condition(c))),
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::NoLegendRuleFor { filter },
                ..
            } => Ability::NoLegendRuleFor {
                filter: self.filter(self.pool.filter(*filter)),
            },
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::Unpreventable { from, combat },
                ..
            } => Ability::Unpreventable {
                from: from.map(|f| self.filter(self.pool.filter(f))),
                combat: *combat,
            },
            AbilityDef::PlayerStatic {
                kind:
                    antikythera_core::card::PlayerStaticKind::CantAttackYou {
                        attackers,
                        planeswalkers,
                        block_yours,
                        block_only,
                    },
                ..
            } => Ability::CantAttackYou {
                filter: self.filter(self.pool.filter(*attackers)),
                planeswalkers: *planeswalkers,
                block_yours: *block_yours,
                block_only: *block_only,
            },
            AbilityDef::PlayerStatic { kind, condition } => Ability::PlayerStatic {
                kind: *kind,
                cond: condition.map(|c| self.static_cond(self.pool.condition(c))),
            },
            AbilityDef::AttackUnless {
                condition,
                attack,
                block,
                negated,
            } => Ability::AttackUnless {
                cond: self.static_cond(self.pool.condition(*condition)),
                attack: *attack,
                block: *block,
                negated: *negated,
            },
            AbilityDef::Toxic(n) => Ability::Mechanic(crate::ast::Mechanic::Toxic(*n)),
            AbilityDef::CombatTax(t) => Ability::CombatTax {
                scope: t.scope,
                generic: t.generic,
                per: t.per,
                cond: t
                    .condition
                    .map(|c| self.static_cond(self.pool.condition(c))),
            },
            AbilityDef::PowerUpAgain => Ability::PowerUpAgain,
            AbilityDef::ExhaustAgain => Ability::ExhaustAgain,
            AbilityDef::CantBeSacrificed => Ability::CantBeSacrificed { token: false },
            AbilityDef::HandSize { whose, delta, set } => Ability::HandSize {
                whose: *whose,
                delta: *delta,
                set: *set,
            },
            AbilityDef::ExtraVote { optional } => Ability::ExtraVote {
                optional: *optional,
            },
            // The enters-with half of "enters or is turned face up" stays a
            // replacement of its own here.
            AbilityDef::AsTurnedFaceUp { kind, n } => Ability::AsTurnedFaceUp {
                enters: false,
                kind: *kind,
                n: *n,
            },
            AbilityDef::CardGrant(g) => Ability::CardGrant {
                // "you may play cards from your graveyard": any card.
                filter: if g.cards == antikythera_core::card::ObjFilter::default() {
                    crate::ast::Filter::default()
                } else {
                    self.filter(&g.cards)
                },
                zone: g.zone,
                players: g.players,
                each: g.each,
                grant: match &g.grant {
                    antikythera_core::card::GrantedWay::Flashback(c) => {
                        crate::ast::Granted::Flashback(c.clone())
                    }
                    antikythera_core::card::GrantedWay::Mayhem(c) => {
                        crate::ast::Granted::Mayhem(c.clone())
                    }
                    antikythera_core::card::GrantedWay::Warp(c) => {
                        crate::ast::Granted::Warp(c.clone())
                    }
                    antikythera_core::card::GrantedWay::Miracle(c) => {
                        crate::ast::Granted::Miracle(c.clone())
                    }
                    antikythera_core::card::GrantedWay::Retrace => crate::ast::Granted::Retrace,
                    antikythera_core::card::GrantedWay::Foretell => crate::ast::Granted::Foretell,
                    antikythera_core::card::GrantedWay::Sneak(c) => {
                        crate::ast::Granted::Sneak(c.clone())
                    }
                    antikythera_core::card::GrantedWay::JumpStart => crate::ast::Granted::JumpStart,
                    antikythera_core::card::GrantedWay::BeamMeUp => crate::ast::Granted::BeamMeUp,
                    antikythera_core::card::GrantedWay::Cast(r) => {
                        crate::ast::Granted::Cast(r.clone())
                    }
                    antikythera_core::card::GrantedWay::Ability(a) => {
                        crate::ast::Granted::Ability(Box::new(self.ability(self.pool.ability(*a))))
                    }
                },
                cond: g
                    .condition
                    .map(|c| self.static_cond(self.pool.condition(c))),
            },
            AbilityDef::CastFree {
                spells,
                from_hand,
                max,
                limit,
            } => Ability::CastFree {
                spells: self.filter(spells),
                from_hand: *from_hand,
                max: max.as_ref().map(|c| self.cda_count(c)),
                limit: *limit,
            },
            AbilityDef::PlayFromTop {
                lands,
                spells,
                once,
                more,
            } => Ability::PlayFromTop {
                lands: *lands,
                spells: spells.as_ref().map(|f| self.filter(f)),
                once: *once,
                more: crate::ast::TopMore {
                    look: more.look,
                    cond: more
                        .condition
                        .map(|c| self.static_cond(self.pool.condition(c))),
                    flash: more.flash,
                    life: more.life,
                    counter: more.counter,
                    wording: crate::ast::TopWording::Split,
                    lands_filtered: more.lands_filtered,
                },
            },
            AbilityDef::PlayExiled {
                lands,
                spells,
                your_turn,
                owned,
                look,
                more,
            } => Ability::PlayExiled {
                lands: *lands,
                spells: spells.as_ref().map(|f| self.filter(f)),
                your_turn: *your_turn,
                owned: *owned,
                look: *look,
                more: crate::ast::PlayExiledMore {
                    any_type: more.spend == antikythera_core::card::SpendAs::AnyType,
                    any_color: more.spend == antikythera_core::card::SpendAs::AnyColor,
                    flash: more.flash,
                    finality: more.finality,
                    life: more.life,
                    remove: more.remove,
                    once: more.once,
                    once_late: false,
                    free: more.free,
                    this_turn: more.this_turn,
                    counter: more.counter,
                    not_owned: more.not_owned,
                    the_card: false,
                    condition: more
                        .condition
                        .map(|c| Box::new(self.static_cond(self.pool.condition(c)))),
                },
            },
            AbilityDef::TopRevealed {
                players,
                hands,
                opponents,
            } => Ability::TopRevealed {
                players: *players,
                hands: *hands,
                opponents: *opponents,
            },
            AbilityDef::MayLook {
                top,
                face_down,
                opponents,
            } => Ability::MayLook {
                top: *top,
                face_down: *face_down,
                opponents: *opponents,
            },
            AbilityDef::CrewsAs {
                saddles,
                toughness,
                plus,
            } => Ability::CrewsAs {
                saddles: *saddles,
                toughness: *toughness,
                plus: *plus,
            },
            AbilityDef::CostChange(c) if c.grant.as_ref().is_some_and(|g| g.alt.is_some()) => {
                let g = c.grant.as_deref().expect("checked");
                Ability::SpellsAlt {
                    filter: self.filter(&c.spells),
                    from: c.from,
                    cost: Box::new(self.cost(g.alt.as_deref().expect("checked"))),
                    once: g.alt_once,
                }
            }
            AbilityDef::CostChange(c)
                if c.grant.is_some() && c.generic == 0 && c.cond.is_none() =>
            {
                let g = c.grant.as_deref().expect("checked");
                Ability::SpellsHave {
                    filter: self.filter(&c.spells),
                    from: c.from,
                    whose: c.whose,
                    keywords: keywords(g.keywords),
                    storm: g.storm,
                    affinity: g.affinity.as_ref().map(|f| self.filter(f)),
                    uncounterable: g.uncounterable,
                    spend: (g.spend != antikythera_core::card::SpendAs::Normal).then_some((
                        g.spend,
                        false,
                        g.spend_abilities,
                        g.abilities_only,
                    )),
                    // "you control": the stack keywords.
                    control: g
                        .keywords
                        .contains(antikythera_core::card::Keyword::Lifelink)
                        || g.keywords
                            .contains(antikythera_core::card::Keyword::SplitSecond)
                        || g.keywords
                            .contains(antikythera_core::card::Keyword::Deathtouch)
                        || g.keywords.contains(antikythera_core::card::Keyword::Wither),
                    conspire: g.conspire,
                    casualty: g.casualty,
                    ripple: g.ripple,
                    replicate: g.replicate,
                    first: c.first,
                    joined: false,
                    cards_own: false,
                }
            }
            AbilityDef::CostChange(c) if !c.pay_life.is_colorless() => Ability::PayLifeFor {
                filter: self.filter(&c.spells),
                color: c.pay_life.iter().next().expect("a color"),
                all: c.pay_life_all,
            },
            AbilityDef::CostChange(c) => Ability::CostChange {
                filter: self.filter(&c.spells),
                whose: c.whose,
                generic: c.generic,
                cond: c.cond.map(|i| self.static_cond(self.pool.condition(i))),
                per: c.per,
                first: c.first,
                flash: c
                    .grant
                    .as_ref()
                    .is_some_and(|g| g.keywords.contains(antikythera_core::card::Keyword::Flash)),
                from: c.from,
                floor: c.floor,
                off_turn: c.off_turn,
                less_colors: c.less_colors,
                colored_only: c.less_colored_only,
                per_caster: c.per_caster,
                and_abilities: false,
                target: c.target.as_ref().map(|t| crate::ast::CostTarget {
                    this: t.this,
                    you: t.you,
                    filter: t.filter.as_ref().map(|f| self.filter(f)),
                    each: t.each,
                }),
            },
            AbilityDef::SacForMana(m) => Ability::SacMana(*m),
            AbilityDef::RestrictedMana { mana, restriction } => Ability::RestrictedMana {
                mana: vec![*mana],
                restriction: self.mana_restriction(restriction),
            },
            AbilityDef::XManaColor(c) => Ability::XManaColor(*c),
            AbilityDef::SpendOnlyFrom { from, this_way } => Ability::SpendOnlyFrom {
                from: self.filter(from),
                this_way: *this_way,
            },
            AbilityDef::BlockRule(r) => Ability::BlockRule(match r {
                antikythera_core::card::BlockRule::NotBy(f) => {
                    crate::ast::BlockRule::NotBy(self.filter(f))
                }
                antikythera_core::card::BlockRule::OnlyBy(f) => {
                    crate::ast::BlockRule::OnlyBy(self.filter(f))
                }
                antikythera_core::card::BlockRule::AtMostOne => crate::ast::BlockRule::AtMostOne,
                antikythera_core::card::BlockRule::NotByGreaterPower => {
                    crate::ast::BlockRule::NotByGreaterPower
                }
                antikythera_core::card::BlockRule::NotByLesserPower => {
                    crate::ast::BlockRule::NotByLesserPower
                }
                antikythera_core::card::BlockRule::BlocksOnly(f) => {
                    crate::ast::BlockRule::BlocksOnly(self.filter(f))
                }
                antikythera_core::card::BlockRule::CantBlock(f) => {
                    crate::ast::BlockRule::CantBlock(self.filter(f))
                }
                antikythera_core::card::BlockRule::MinBlockers(n) => {
                    crate::ast::BlockRule::MinBlockers(*n)
                }
                antikythera_core::card::BlockRule::BlocksShadow { had } => {
                    crate::ast::BlockRule::BlocksShadow { had: *had }
                }
                antikythera_core::card::BlockRule::BlocksLandwalk => {
                    crate::ast::BlockRule::BlocksLandwalk
                }
                antikythera_core::card::BlockRule::BlocksAdditional(n) => {
                    crate::ast::BlockRule::BlocksAdditional(*n)
                }
                antikythera_core::card::BlockRule::BlocksAsReach(f) => {
                    crate::ast::BlockRule::BlocksAsReach(self.filter(f))
                }
            }),
            AbilityDef::Enchant(t) => Ability::Enchant(self.target(*t)),
            AbilityDef::Spell { targets, effects } => Ability::Spell {
                targets: targets.iter().map(|t| self.target(*t)).collect(),
                effects: self.sentences(effects),
            },
            AbilityDef::Modal(modes) => {
                // "Choose two": only pairs; the first ones, (0, 1), (0, 2),
                // ..., give every single mode.
                if let Some(singles) = self.modal_two(modes) {
                    return Ability::ModalTwo(singles);
                }
                let both = modes.iter().any(|m| m.split.is_some());
                let modes: Vec<Mode> = modes
                    .iter()
                    .filter(|m| m.split.is_none())
                    .map(|m| self.mode(m))
                    .collect();
                if both {
                    Ability::ModalBoth(modes)
                } else {
                    Ability::Modal(modes)
                }
            }
            AbilityDef::Activated(act) => {
                // "Equip Knight {1}": a filter of creatures of one type you
                // control.
                let equip_target = match act.targets.as_slice() {
                    [TargetSpec::CreatureYouControl] => true,
                    [TargetSpec::Filtered(f)] => {
                        let f = self.pool.filter(*f);
                        f.who == Some(antikythera_core::card::Who::You)
                            && f.types == TypeSet::of([antikythera_core::card::CardType::Creature])
                            && f.subtypes.len() == 1
                    }
                    _ => false,
                };
                let equip = act.sorcery_speed
                    && equip_target
                    && act.effects
                        == [CoreEffect::Attach {
                            what: CoreRecipient::Source,
                            to: CoreRecipient::Target(0),
                        }]
                    && !act.cost.tap
                    && act.cost.sacrifice.is_none();
                let mut cost = self.cost(&act.cost);
                cost.sorcery = act.sorcery_speed;
                cost.per_turn = act.per_turn;
                cost.conditions = act.conditions.iter().map(|c| self.static_cond(c)).collect();
                cost.restrict = (0..cost.conditions.len()).map(Restrict::Cond).collect();
                if cost.sorcery && !cost.restrict.is_empty() {
                    cost.restrict.push(Restrict::Sorcery);
                }
                if cost.per_turn == 1 && !cost.restrict.is_empty() {
                    cost.restrict.push(Restrict::Once);
                }
                if act.once_ever {
                    cost.once_ever = true;
                    cost.restrict.push(Restrict::OnceEver);
                }
                cost.keyword = act.keyword;
                cost.activators = act.activators;
                Ability::Activated {
                    cost,
                    targets: act.targets.iter().map(|t| self.target(*t)).collect(),
                    effects: self.sentences(&act.effects),
                    equip,
                    cycling: act.cycling,
                }
            }
            // Keyword lines that compile to a trigger of their own.
            AbilityDef::Triggered(t)
                if matches!(t.effects.as_slice(), [CoreEffect::Fabricate { .. }]) =>
            {
                let [CoreEffect::Fabricate { count, .. }] = t.effects.as_slice() else {
                    unreachable!("matched above")
                };
                Ability::Mechanic(crate::ast::Mechanic::Fabricate(*count))
            }
            AbilityDef::Triggered(t)
                if matches!(t.effects.as_slice(), [CoreEffect::Hideaway { .. }]) =>
            {
                let [CoreEffect::Hideaway { count }] = t.effects.as_slice() else {
                    unreachable!("matched above")
                };
                Ability::Mechanic(crate::ast::Mechanic::Hideaway(*count))
            }
            AbilityDef::Triggered(t)
                if matches!(
                    t.effects.as_slice(),
                    [CoreEffect::ExileTop {
                        who: CoreRecipient::TriggeringPlayer,
                        count: antikythera_core::card::Num::N(1),
                        face: antikythera_core::card::ExileFace::Up,
                    }]
                ) && matches!(
                    t.trigger,
                    TriggerSpec::DealsCombatDamageToPlayer(
                        antikythera_core::card::TriggerObj::This
                    )
                ) =>
            {
                Ability::Mechanic(crate::ast::Mechanic::Ingest)
            }
            AbilityDef::Triggered(t)
                if t.condition == Some(antikythera_core::card::Condition::NotRenowned) =>
            {
                let n = match t.effects.first() {
                    Some(CoreEffect::AddCounters {
                        count: antikythera_core::card::Num::N(n),
                        ..
                    }) => *n,
                    _ => 1,
                };
                Ability::Mechanic(crate::ast::Mechanic::Renown(n))
            }
            AbilityDef::Triggered(t)
                if t.condition == Some(antikythera_core::card::Condition::Evolves) =>
            {
                Ability::Mechanic(crate::ast::Mechanic::Evolve)
            }
            AbilityDef::Triggered(t)
                if t.condition == Some(antikythera_core::card::Condition::Increments) =>
            {
                Ability::Mechanic(crate::ast::Mechanic::Increment)
            }
            AbilityDef::Replacement(ReplacementAbility {
                replacement: antikythera_core::card::Replacement::EnterWithCountersMay { haste, .. },
                ..
            }) => Ability::Mechanic(if *haste {
                crate::ast::Mechanic::Riot
            } else {
                crate::ast::Mechanic::Unleash
            }),
            AbilityDef::Triggered(t) => Ability::Triggered {
                // "for the first time each turn" carries its own limit.
                limit: if t.trigger == TriggerSpec::TargetedFirstTime {
                    antikythera_core::card::TurnLimit::None
                } else {
                    t.limit
                },
                trigger: self.trigger(&t.trigger),
                // Meld's condition is the effect's (`Effect::Meld`).
                condition: t
                    .condition
                    .filter(|c| *c != antikythera_core::card::Condition::MeldPair)
                    .map(|c| match c {
                        antikythera_core::card::Condition::Static(i) => {
                            crate::ast::TrigCond::Static(self.static_cond(self.pool.condition(i)))
                        }
                        antikythera_core::card::Condition::While(i)
                        | antikythera_core::card::Condition::WhileSecond(i) => {
                            crate::ast::TrigCond::While(self.static_cond(self.pool.condition(i)))
                        }
                        antikythera_core::card::Condition::AlsoOnBattlefield(None) => {
                            crate::ast::TrigCond::OrBattlefield
                        }
                        antikythera_core::card::Condition::AlsoOnBattlefield(Some(i)) => {
                            crate::ast::TrigCond::OrBattlefieldOnly(
                                self.static_cond(self.pool.condition(i)),
                            )
                        }
                        other => crate::ast::TrigCond::Core(other),
                    }),
                targets: t.targets.iter().map(|x| self.target(*x)).collect(),
                effects: self.sentences(&t.effects),
                from_graveyard: t.from_graveyard,
                from_exile: t.from_exile,
            },
            AbilityDef::Replacement(ReplacementAbility {
                replacement:
                    antikythera_core::card::Replacement::EnterWithCounterChoice { kinds, cond },
                ..
            }) => Ability::Mechanic(crate::ast::Mechanic::CounterChoice(*kinds, cond.is_some())),
            AbilityDef::Replacement(ReplacementAbility {
                replacement: antikythera_core::card::Replacement::EnterWithTwoCountersOf { kinds },
                ..
            }) => Ability::Mechanic(crate::ast::Mechanic::CounterChoiceTwo(*kinds)),
            AbilityDef::Replacement(ReplacementAbility {
                replacement: antikythera_core::card::Replacement::EnterTappedUnless(i),
                ..
            }) => match self.pool.condition(*i) {
                StaticCondition::Not(c) => Ability::EntersTappedIf(self.static_cond(c)),
                c => Ability::EntersTappedUnless(self.static_cond(c)),
            },
            AbilityDef::Replacement(ReplacementAbility {
                replacement:
                    antikythera_core::card::Replacement::EnterTappedUnlessReveal { filter, or, behold },
                ..
            }) => Ability::EntersTappedUnlessReveal {
                filter: self.filter(self.pool.filter(*filter)),
                or: or.map(|c| self.static_cond(self.pool.condition(c))),
                behold: *behold,
            },
            AbilityDef::Replacement(ReplacementAbility {
                replacement:
                    antikythera_core::card::Replacement::EnterWithCountersIf { n, cond, kind },
                ..
            }) => match self.pool.condition(*cond) {
                StaticCondition::Escaped => {
                    Ability::Mechanic(crate::ast::Mechanic::EscapesWith(*n))
                }
                // The keywords come back as a separate conditional static.
                StaticCondition::Kicked
                    if *kind == antikythera_core::card::CounterKind::PlusOnePlusOne =>
                {
                    Ability::Mechanic(crate::ast::Mechanic::KickedWith(*n, None, Vec::new()))
                }
                c if *c == StaticCondition::happened(TurnEvent::Damaged, TurnWho::Opponent)
                    && *kind == antikythera_core::card::CounterKind::PlusOnePlusOne =>
                {
                    Ability::Mechanic(crate::ast::Mechanic::Bloodthirst(*n))
                }
                c => Ability::EntersWithIf {
                    n: *n,
                    kind: *kind,
                    cond: self.static_cond(c),
                    first: false,
                    more: None,
                },
            },
            AbilityDef::Replacement(ReplacementAbility {
                replacement: antikythera_core::card::Replacement::EnterUnderOpponent,
                ..
            }) => Ability::EntersUnderOpponent,
            AbilityDef::Replacement(ReplacementAbility {
                replacement: antikythera_core::card::Replacement::EnterDoing,
                then,
                condition,
                ..
            }) => Ability::AsEntersDo {
                cond: condition.map(|c| self.static_cond(self.pool.condition(c))),
                effects: self.sentences(then),
            },
            AbilityDef::Replacement(r) => Ability::Replacement(self.replacement(r)),
            AbilityDef::Static(s) => Ability::Static {
                filter: self.filter(&s.affected),
                mods: s.parts.iter().map(|m| self.modification(m)).collect(),
                condition: s.condition.as_ref().map(|c| self.static_cond(c)),
                cond_first: false,
                cond_if: false,
                instead: false,
                otherwise: Vec::new(),
            },
            AbilityDef::EntersAsCopy(f, way) => match way.cond {
                Some(c) => Ability::EntersAsCopyIf(
                    self.filter(f),
                    antikythera_core::card::EntersCopy { cond: None, ..*way },
                    self.static_cond(self.pool.condition(c)),
                ),
                None => Ability::EntersAsCopy(self.filter(f), *way),
            },
            AbilityDef::AsEntersChoose(k) => Ability::AsEntersChoose {
                kind: self.choice_kind(*k),
                joined: false,
            },
        }
    }

    fn choice_kind(&self, k: CoreChoiceKind) -> ChoiceKind {
        match k {
            CoreChoiceKind::Color { except } => ChoiceKind::Color { except },
            CoreChoiceKind::Colors => ChoiceKind::Colors,
            CoreChoiceKind::CreatureType { except } => ChoiceKind::CreatureType {
                except: except.map(|s| self.pool.subtype_name(s).to_string()),
            },
            CoreChoiceKind::LandType(set) => ChoiceKind::LandType(colors(set)),
            CoreChoiceKind::Named(n) => {
                ChoiceKind::Named((1..=n).map(|i| format!("Option {i}")).collect())
            }
            CoreChoiceKind::Coin => {
                ChoiceKind::Named(vec!["Heads".to_string(), "Tails".to_string()])
            }
            CoreChoiceKind::CardName { nonland, look } => ChoiceKind::CardName { nonland, look },
            CoreChoiceKind::CardNameOf(k) => ChoiceKind::CardNameOf(k),
            CoreChoiceKind::Parity => ChoiceKind::Parity,
            CoreChoiceKind::CreatureTypeIn { types, len } => ChoiceKind::CreatureTypeIn(
                types[..usize::from(len)]
                    .iter()
                    .map(|s| self.pool.subtype_name(*s).to_string())
                    .collect(),
            ),
            CoreChoiceKind::Number { min, max } => ChoiceKind::Number { min, max },
            CoreChoiceKind::CardType { except, look, only } => ChoiceKind::CardType {
                except,
                look,
                only: only.iter().collect(),
            },
            CoreChoiceKind::Player { opponent } => ChoiceKind::Player { opponent },
            CoreChoiceKind::OtherCreatureYouControl => ChoiceKind::OtherCreatureYouControl,
            CoreChoiceKind::CreatureYouControlAttach => ChoiceKind::CreatureYouControlAttach,
        }
    }
}

/// The engine's `CastRider` with the default wording; `None` for none.
fn ast_rider(
    r: antikythera_core::card::CastRider,
    more_opponents: bool,
) -> Option<crate::ast::Rider> {
    (!r.is_none()).then_some(crate::ast::Rider {
        spend: r.spend,
        wording: crate::ast::SpendWording::CanBeSpent,
        more: r.more,
        more_opponents,
        exile: r.exile,
        exile_words: 0,
        life: r.life,
        each: false,
        land_tapped: r.land_tapped,
        waterbend: r.waterbend,
        your_turn: r.your_turn,
        free_equipment: r.free_equipment,
    })
}
