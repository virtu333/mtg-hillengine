//! Compiles the syntax tree into `antikythera_core::card::CardDef`s in a
//! `CardPool`: interns subtypes, resolves token and emblem names, registers
//! delayed triggered abilities, and fills in the rendered Oracle text.

use std::collections::HashMap;

use antikythera_core::card::{
    AbilityDef, ActivatedAbility, Affects as CoreAffects, Builder, CardPool, CardRef,
    ChoiceKind as CoreChoiceKind, CopyExcept, Cost as CoreCost, Effect as CoreEffect, EffectCond,
    Keyword, KeywordSet, Mode as CoreMode, Modification, Num, ObjFilter,
    Recipient as CoreRecipient, Relation, ReplacementAbility, Replaces as CoreReplaces,
    SacCost as CoreSacCost, Same, SameOf, SameWhat, StaticAbility, StaticCondition, SubtypeSet,
    SupertypeSet, TargetSpec, TriggerObj as CoreTriggerObj, TriggerSpec, TriggeredAbility,
    TurnCount, TurnEvent, TurnWho, TypeSet, Who,
};
use antikythera_core::mana::{Color, ColorSet, Mana};
use thiserror::Error;

use crate::ast::{
    Ability, Affects, Card, ChoiceKind, Cost, Effect, Filter, InsteadCond, Kind, Mechanic, Mod,
    Recipient, Replacement, Replaces, SacCost, SameRef, Sentence, StaticCond, Target, Trigger,
    TriggerObj,
};
use crate::render::{self, Lookup};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[error("{card}: {message}")]
pub struct CompileError {
    pub card: String,
    pub message: String,
}

/// Compile definitions into a pool, in the order given. Tokens and emblems
/// must come before the cards that create them.
pub fn compile_all(cards: &[Card]) -> Result<CardPool, CompileError> {
    let mut pool = CardPool::new();
    let by_name: HashMap<&str, &Card> = cards.iter().map(|c| (c.name.as_str(), c)).collect();
    for c in cards {
        add_card(&mut pool, c, &by_name)?;
    }
    if let Some(n) = pool.unfilled_reservation() {
        return Err(CompileError {
            card: n.to_string(),
            message: "named by another card but never defined".to_string(),
        });
    }
    // The dungeon cards (CR 309), after the tokens their rooms make.
    antikythera_core::dungeons::add_dungeons(&mut pool);
    Ok(pool)
}

/// Every card of `cards` that fails to compile, with its error: each card
/// is compiled in turn as `compile_all` would, going on past a failure
/// (the gate counts each as a failure, not only the first).
pub fn compile_errors(cards: &[Card]) -> Vec<CompileError> {
    let mut pool = CardPool::new();
    let by_name: HashMap<&str, &Card> = cards.iter().map(|c| (c.name.as_str(), c)).collect();
    let mut out = Vec::new();
    for c in cards {
        if let Err(e) = add_card(&mut pool, c, &by_name) {
            out.push(e);
        }
    }
    if out.is_empty()
        && let Some(n) = pool.unfilled_reservation()
    {
        out.push(CompileError {
            card: n.to_string(),
            message: "named by another card but never defined".to_string(),
        });
    }
    out
}

/// Mobilize's triggered ability, its count and its tokens' attacking
/// filled in by `expand_mechanic`.
/// Keyword abilities whose expansion is written in the DSL (CR 702): `N`
/// stands for the keyword's number. No groups or counts: they would be
/// another card's.
const KEYWORD_EXPANSIONS: &str = "card \"Keywords\" {
  triggered whenever this attacks: defending player sacrifices N permanent
  triggered from graveyard whenever creature is put into your graveyard from battlefield: you may pay COST; if you do, return this to hand; otherwise, exile this
}";

/// The `i`th ability of `KEYWORD_EXPANSIONS`, its `N` replaced by `n` and
/// `COST` by `cost`.
fn keyword_expansion(i: usize, n: u32, cost: Option<&antikythera_core::mana::ManaCost>) -> Ability {
    let line = KEYWORD_EXPANSIONS
        .lines()
        .nth(i + 1)
        .expect("a keyword expansion")
        .replace("COST", &cost.map(ToString::to_string).unwrap_or_default())
        .replace('N', &n.to_string());
    let mut cards = crate::parse(&format!("card \"Keywords\" {{\n{line}\n}}"))
        .expect("keyword expansions parse");
    cards.remove(0).abilities.remove(0)
}

/// Champion's second ability (CR 702.72a).
const CHAMPION_RETURN: &str = "card \"Champion\" {
  triggered when this leaves the battlefield: return exiled card to battlefield
}";

const MOBILIZE: &str = "card \"Mobilize\" {
  triggered whenever this attacks: create 1 tapped \"1/1 red Warrior creature\"; delayed those tokens: sacrifice those tokens at beginning of the next end step
}";

/// The token Empower Jace creates.
pub const JACE_TOKEN: &str = "Jace planeswalker";

/// Sort definitions into compile order: tokens, then emblems, then cards,
/// each group by name.
pub fn compile_order(cards: &mut [Card]) {
    // A token whose ability creates a token ("When this token dies, create
    // a Food token") comes after the tokens it creates; one that creates a
    // token that creates a token after both (Reef Worm's Fish, Whale and
    // Kraken).
    let created = |c: &Card| -> Vec<String> {
        c.abilities
            .iter()
            .flat_map(|a| match a {
                Ability::Triggered { effects, .. }
                | Ability::Activated { effects, .. }
                | Ability::Spell { effects, .. } => effects.as_slice(),
                _ => &[],
            })
            .flat_map(|s| &s.effects)
            .filter_map(|e| match e {
                Effect::CreateToken { token, .. } => Some(token.clone()),
                _ => None,
            })
            .collect()
    };
    let makes: HashMap<String, Vec<String>> = cards
        .iter()
        .filter(|c| c.kind == Kind::Token)
        .map(|c| (c.name.clone(), created(c)))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    // How many tokens deep a token's creations go (0: it makes none).
    let depth = |name: &str| -> u8 {
        let mut d = 0u8;
        let mut level: Vec<&str> = vec![name];
        while d < 8 {
            let next: Vec<&str> = level
                .iter()
                .filter_map(|n| makes.get(*n))
                .flatten()
                .map(String::as_str)
                .collect();
            if level.iter().all(|n| !makes.contains_key(*n)) {
                break;
            }
            d += 1;
            level = next;
        }
        d
    };
    let rank = |c: &Card| match c.kind {
        Kind::Token => depth(&c.name),
        Kind::Emblem => 9,
        Kind::Card => 10,
    };
    // A `Card` is large, and a sort moves each one many times; with the
    // whole corpus that was a quarter of start-up. Sort the positions,
    // then move each card once.
    let ranks: Vec<u8> = cards.iter().map(rank).collect();
    let mut order: Vec<usize> = (0..cards.len()).collect();
    order.sort_by(|&a, &b| {
        ranks[a]
            .cmp(&ranks[b])
            .then_with(|| cards[a].name.cmp(&cards[b].name))
            .then(a.cmp(&b))
    });
    // `order[i]` is the card that belongs at `i`: follow each cycle.
    for start in 0..order.len() {
        let mut i = start;
        while order[i] != start && order[i] != i {
            let from = order[i];
            cards.swap(i, from);
            order[i] = i;
            i = from;
        }
        order[i] = i;
    }
    debug_assert!(cards.is_sorted_by(|a, b| (rank(a), &a.name) <= (rank(b), &b.name)));
}

/// Compile one definition into the pool.
#[allow(clippy::implicit_hasher, clippy::too_many_lines)] // one step per kind of face
pub fn add_card(
    pool: &mut CardPool,
    card: &Card,
    by_name: &HashMap<&str, &Card>,
) -> Result<CardRef, CompileError> {
    // Faces first (CR 709, 712, 715): each is its own definition, under its
    // own name unless another definition already has that name.
    let mut faces = Vec::new();
    for f in &card.faces {
        let prev = pool.lookup(&f.name);
        // CR 710.1c: a flip card's flipped half keeps its mana cost (and so
        // its color).
        let flipped;
        let f = if card.layout == antikythera_core::card::Layout::Flip {
            let mut g = f.clone();
            g.cost.clone_from(&card.cost);
            flipped = g;
            &flipped
        } else {
            f
        };
        let mut c = Compiler {
            pool,
            card: f,
            lookup: by_name,
            groups: Vec::new(),
            many: None,
            tmap: TargetMap::default(),
            implied: Vec::new(),
            implied_used: std::rc::Rc::default(),
            chose_target: None,
            created_tokens: false,
            scavenge: None,
            station: None,
            delayed_targets: Vec::new(),
            own_targets: None,
            sunburst: None,
            extort: None,
            they_twins: Vec::new(),
            rampage: None,
            battle_cry: None,
            token: None,
            cast_snapshot: None,
            granting: false,
            delayed_counts: Vec::new(),
            counts_len: 0,
            reveal_who: None,
            reveal_creature: false,
        };
        let from = c.pool.ability_count();
        let mut def = c.card()?;
        let to = pool.ability_count();
        // A face's own linked abilities (CR 607.2a), and "the exiled cards
        // used to craft it" on a back face (CR 702.167c).
        link_exiles(&mut def);
        let r = pool.add(def);
        pool.set_counts_owner(from, to, r);
        if let Some(prev) = prev {
            pool.alias(&f.name, prev);
        }
        faces.push(r);
    }
    // CR 702.102: the fused split spell, a third face.
    if card.layout == antikythera_core::card::Layout::Split
        && let [l, r] = faces.as_slice()
        && card
            .faces
            .iter()
            .all(|f| f.keywords.contains(&Keyword::Fuse))
        && let Some(f) = pool.add_fused(&card.name, *l, *r)
    {
        faces.push(f);
    }
    // The token a keyword makes of the card (embalm, eternalize,
    // offspring): its own definition, under a key, named like the card.
    // A second `except` block (`except alt`, Ember Island Production): a
    // definition holding it, named `<card> (except alt)`, whose
    // exceptions `with exceptions alt` applies.
    // An Aura's or Equipment's `except` block, for a copy made by the
    // ability it grants (Splinter Twin: "..., except it has haste."): a
    // definition `<card> (except)` the same way, since the ability's
    // source is the permanent it is attached to.
    let granted_except = card.except.as_ref().filter(|_| {
        card.subtypes
            .iter()
            .any(|s| s == "Aura" || s == "Equipment")
    });
    for (x, key) in [
        (card.except_alt.as_ref(), "except alt"),
        (granted_except, "except"),
    ] {
        let Some(x) = x else {
            continue;
        };
        let mut t = card.clone();
        t.kind = Kind::Token;
        t.display_name = Some(card.name.clone());
        t.name = format!("{} ({key})", card.name);
        t.oracle_id = None;
        t.abilities.clear();
        t.faces.clear();
        t.except = Some(x.clone());
        t.except_alt = None;
        let mut c = Compiler {
            pool,
            card: &t,
            lookup: by_name,
            groups: Vec::new(),
            many: None,
            tmap: TargetMap::default(),
            implied: Vec::new(),
            implied_used: std::rc::Rc::default(),
            chose_target: None,
            scavenge: None,
            station: None,
            delayed_targets: Vec::new(),
            own_targets: None,
            sunburst: None,
            extort: None,
            they_twins: Vec::new(),
            rampage: None,
            battle_cry: None,
            token: None,
            cast_snapshot: None,
            granting: false,
            delayed_counts: Vec::new(),
            counts_len: 0,
            reveal_who: None,
            reveal_creature: false,
            created_tokens: false,
        };
        let from = c.pool.ability_count();
        let def = c.card()?;
        let to = pool.ability_count();
        let r = pool.add(def);
        pool.set_counts_owner(from, to, r);
        pool.alias(&t.name, r);
    }
    let token = match derived_token(card) {
        Some(t) => {
            let mut c = Compiler {
                pool,
                card: &t,
                lookup: by_name,
                groups: Vec::new(),
                many: None,
                tmap: TargetMap::default(),
                implied: Vec::new(),
                implied_used: std::rc::Rc::default(),
                chose_target: None,
                created_tokens: false,
                scavenge: None,
                station: None,
                delayed_targets: Vec::new(),
                own_targets: None,
                sunburst: None,
                extort: None,
                they_twins: Vec::new(),
                rampage: None,
                battle_cry: None,
                token: None,
                cast_snapshot: None,
                granting: false,
                delayed_counts: Vec::new(),
                counts_len: 0,
                reveal_who: None,
                reveal_creature: false,
            };
            let from = c.pool.ability_count();
            let def = c.card()?;
            let to = pool.ability_count();
            let r = pool.add(def);
            pool.set_counts_owner(from, to, r);
            pool.alias(&t.name, r);
            Some(r)
        }
        None => None,
    };
    // A Class's levels or a Case's states (CR 716, 719): the card itself
    // is the first, each a definition with the abilities it has then.
    let stages = stage_cards(card);
    let first = stages.first().unwrap_or(card);
    let mut c = Compiler {
        pool,
        card: first,
        lookup: by_name,
        groups: Vec::new(),
        many: None,
        tmap: TargetMap::default(),
        implied: Vec::new(),
        implied_used: std::rc::Rc::default(),
        chose_target: None,
        created_tokens: false,
        scavenge: None,
        station: None,
        delayed_targets: Vec::new(),
        own_targets: None,
        sunburst: None,
        extort: None,
        they_twins: Vec::new(),
        rampage: None,
        battle_cry: None,
        token,
        cast_snapshot: None,
        granting: false,
        delayed_counts: Vec::new(),
        counts_len: 0,
        reveal_who: None,
        reveal_creature: false,
    };
    let from = c.pool.ability_count();
    let mut def = c.card()?;
    let to = pool.ability_count();
    // CR 202.1b: a nonland card printed without a mana cost.
    def.no_mana_cost = card.kind == Kind::Card
        && faces.is_empty()
        && !def.is_land()
        && card.cost.to_string().is_empty();
    link_exiles(&mut def);
    if !stages.is_empty() {
        def.oracle_text = render::oracle_text(card, by_name);
    }
    if !faces.is_empty() {
        def.layout = card.layout;
        def.faces.clone_from(&faces);
        if card.layout == antikythera_core::card::Layout::Split {
            // CR 709.4: outside the stack a split card has both halves'
            // characteristics combined.
            let mut cost = String::new();
            for f in faces.iter().take(2) {
                let fd = pool.get(*f);
                cost.push_str(&fd.mana_cost.to_string());
                def.types = def.types.union(fd.types);
                // "search your library for a Room card" (Central
                // Elevator): the halves' subtypes too.
                for st in fd.subtypes.clone() {
                    if !def.subtypes.contains(&st) {
                        def.subtypes.push(st);
                    }
                }
                // Aftermath and fuse are the card's too, for the zones
                // they work from (CR 702.127a, 702.102a).
                for k in [Keyword::Aftermath, Keyword::Fuse] {
                    if fd.keywords.contains(k) {
                        def.keywords = def.keywords.with(k);
                    }
                }
            }
            def.mana_cost = antikythera_core::mana::ManaCost::parse(&cost).unwrap_or_default();
        } else if let Some((front, _)) = card.name.split_once(" // ") {
            def.name = front.to_string();
        }
    }
    // A token known by a key keeps its plain name off whatever definition
    // already had it.
    let prev = card.display_name.as_deref().and_then(|n| pool.lookup(n));
    let r = pool.add(def);
    // A count in an ability this card grants or creates is read from
    // this card's definition, not from the permanent that has it.
    pool.set_counts_owner(from, to, r);
    if !faces.is_empty() {
        pool.alias(&card.name, r);
        // CR 709.5: a Room's locked and unlocked states.
        pool.add_room_doors(r);
        // A double-faced card's back face turns back into the front (a
        // modal one's too, CR 712.3).
        if matches!(
            card.layout,
            antikythera_core::card::Layout::Transform | antikythera_core::card::Layout::ModalDfc
        ) {
            pool.set_faces(faces[0], card.layout, vec![r]);
        }
    }
    if let Some(display) = &card.display_name {
        pool.alias(&card.name, r);
        if let Some(prev) = prev {
            pool.alias(display, prev);
        }
    }
    if !stages.is_empty() {
        add_stages(pool, card, &stages[1..], r, by_name)?;
    }
    Ok(r)
}

/// Compile a Class's later levels or a solved Case (`stage_cards`) and
/// link them to the card `r` (`CardDef::stages`).
fn add_stages(
    pool: &mut CardPool,
    card: &Card,
    later: &[Card],
    r: CardRef,
    by_name: &HashMap<&str, &Card>,
) -> Result<(), CompileError> {
    let mut refs = vec![r];
    for s in later {
        let mut c = Compiler {
            pool,
            card: s,
            lookup: by_name,
            groups: Vec::new(),
            many: None,
            tmap: TargetMap::default(),
            implied: Vec::new(),
            implied_used: std::rc::Rc::default(),
            chose_target: None,
            created_tokens: false,
            scavenge: None,
            station: None,
            delayed_targets: Vec::new(),
            own_targets: None,
            extort: None,
            they_twins: Vec::new(),
            rampage: None,
            battle_cry: None,
            token: None,
            cast_snapshot: None,
            granting: false,
            delayed_counts: Vec::new(),
            counts_len: 0,
            reveal_who: None,
            reveal_creature: false,
            sunburst: None,
        };
        let from = c.pool.ability_count();
        let mut d = c.card()?;
        let to = pool.ability_count();
        link_exiles(&mut d);
        d.oracle_text.clone_from(&pool.get(r).oracle_text);
        let s = pool.add(d);
        pool.set_counts_owner(from, to, s);
        refs.push(s);
    }
    // Each stage registered under the card's name; the card keeps it.
    pool.alias(&card.name, r);
    pool.set_stages(&refs);
    Ok(())
}

/// A Class's levels (CR 716) or a Case's unsolved and solved states (CR
/// 719), each the card with the abilities it has then; empty for any
/// other card. A Class at level N has the abilities before its level N+1
/// marker, but of the level markers only that one (CR 716.2a); a Case
/// unsolved has its to-solve ability and not its solved ones, and solved
/// the reverse.
fn stage_cards(card: &Card) -> Vec<Card> {
    let levels: Vec<usize> = card
        .abilities
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, Ability::ClassLevel { .. }))
        .map(|(i, _)| i)
        .collect();
    if !levels.is_empty() {
        let mut out = Vec::new();
        for k in 0..=levels.len() {
            let end = levels.get(k).copied().unwrap_or(card.abilities.len());
            let abilities = card.abilities[..end]
                .iter()
                .filter(|a| !matches!(a, Ability::ClassLevel { .. }))
                .chain(levels.get(k).map(|i| &card.abilities[*i]))
                .cloned()
                .collect();
            out.push(Card {
                abilities,
                ..card.clone()
            });
        }
        return out;
    }
    let case = card
        .abilities
        .iter()
        .any(|a| matches!(a, Ability::ToSolve(_) | Ability::Solved(_)));
    if !case {
        return Vec::new();
    }
    let unsolved = card
        .abilities
        .iter()
        .filter(|a| !matches!(a, Ability::Solved(_)))
        .cloned()
        .collect();
    let solved = card
        .abilities
        .iter()
        .filter(|a| !matches!(a, Ability::ToSolve(_)))
        .map(|a| match a {
            Ability::Solved(inner) => inner.as_ref().clone(),
            other => other.clone(),
        })
        .collect();
    vec![
        Card {
            abilities: unsolved,
            ..card.clone()
        },
        Card {
            abilities: solved,
            ..card.clone()
        },
    ]
}

struct Compiler<'a> {
    pool: &'a mut CardPool,
    card: &'a Card,
    lookup: &'a dyn Lookup,
    /// The pool's filter id of each of the card's groups.
    groups: Vec<u16>,
    /// The index of the variable target group (CR 601.2c) of the ability
    /// being compiled, whose targets run to the end of the list.
    many: Option<usize>,
    /// How the targets as written map to the engine's (`target_index`).
    tmap: TargetMap,
    /// Per group, the choice its filter implies ("of the color of your
    /// choice"), made as the effect using it resolves.
    implied: Vec<Option<CoreChoiceKind>>,
    /// Set as an effect's recipient uses such a group.
    implied_used: std::rc::Rc<std::cell::Cell<Option<CoreChoiceKind>>>,
    /// The target named by the last `choose up to that much target ...`
    /// ("Choose up to that many target creatures you control. Put a +1/+1
    /// counter on each of them."), for "each of them" after it.
    chose_target: Option<Recipient>,
    /// Tokens were created earlier in the ability ("Create two ... Cadet.
    /// If this spell was cast from a graveyard, put a +1/+1 counter on each
    /// of them ...", Recursive Recruitment: the conditional sentence is
    /// compiled on its own).
    created_tokens: bool,
    /// Scavenge's count (the card's power), once added to the counts.
    scavenge: Option<u8>,
    /// Station's count (the tapped creature's power), likewise.
    station: Option<u8>,
    /// A delayed ability's own targets (`you earthbend 4`), gathered as its
    /// effects compile.
    delayed_targets: Vec<TargetSpec>,
    /// The ability's targets that a delayed ability in its effects declares
    /// (`ast::Effect::Delayed::own_targets`): their first index, and their
    /// specs, which that delayed ability takes.
    own_targets: Option<(usize, Vec<TargetSpec>)>,
    /// Sunburst's count (colors of mana spent), in `counts`.
    sunburst: Option<u8>,
    /// Extort's count (the life lost this way), once added to the counts.
    extort: Option<u8>,
    /// `(i, twin)`: a count `i` over what "they control" (compiled as an
    /// opponent's) and its twin over what you control, for "Each player
    /// loses 1 life for each creature they control" (Stronghold
    /// Discipline): you, then each opponent, with their own count.
    they_twins: Vec<(u8, u8)>,
    /// Rampage's count (creatures blocking it beyond the first), likewise.
    rampage: Option<u8>,
    /// Battle cry's group ("each other attacking creature"), in `groups`.
    battle_cry: Option<u16>,
    /// The token embalm, eternalize, or offspring creates, compiled
    /// before the card (`derived_token`).
    token: Option<CardRef>,
    /// The condition a spell's `AsCast` condition judges as it is cast.
    cast_snapshot: Option<StaticCondition>,
    /// Compiling the mods of a static ability of the attached permanent
    /// ("enchanted", "equipped"): a quoted ability may name its `granter`.
    granting: bool,
    /// Counts read only by a delayed ability about one of the creating
    /// ability's targets ("At the beginning of your next upkeep, ... discard
    /// cards equal to that creature's toughness."): the count's index and
    /// what it becomes, the triggering object's stat (CR 603.7c), since the
    /// delayed ability has no targets of its own.
    delayed_counts: Vec<(usize, antikythera_core::card::CountExpr)>,
    /// How many counts the card has before its abilities compile; a count
    /// an effect adds (`delayed_counts` at or past it) is appended.
    counts_len: usize,
    /// The player named by the last `<who> reveals until ...`, for "That
    /// player puts that card onto the battlefield" after it (Transmogrify).
    reveal_who: Option<Recipient>,
    /// The last `reveals until` was until a creature card.
    reveal_creature: bool,
}

impl Compiler<'_> {
    fn err<T>(&self, message: impl Into<String>) -> Result<T, CompileError> {
        Err(CompileError {
            card: self.card.name.clone(),
            message: message.into(),
        })
    }

    /// "Target player gains life equal to the greatest power among
    /// creatures they control": a plain `they control` counts an
    /// opponent's (`Who::Opponents`), wrong when the target is you
    /// (Inscription of Abundance, Burden of Greed); `they N control` counts
    /// that target's.
    fn they_control_for_target(&self, amount: Num, who: Recipient) -> Result<(), CompileError> {
        let (Num::Count(i), Recipient::Target(n)) = (amount, who) else {
            return Ok(());
        };
        let they = |f: &Filter| f.they_control && f.that_player.is_none();
        let bad =
            self.card
                .counts
                .get(usize::from(i))
                .is_some_and(|c| match &c.expr {
                    crate::ast::CountExpr::Permanents(f)
                    | crate::ast::CountExpr::GreatestPower(f) => they(f),
                    _ => false,
                });
        if bad {
            return self.err(format!(
                "`they control` here counts an opponent's, not target {}'s: write `they {} control`",
                n + 1,
                n + 1
            ));
        }
        Ok(())
    }

    /// A delayed ability with no targets of its own, about the creating
    /// ability's target `about` (or `usize::MAX`: another recipient), whose
    /// effects read a target's power, toughness, or mana value through the
    /// card's counts ("add X mana ..., where X is that spell's mana value",
    /// Plasm Capture): those counts read the triggering object instead
    /// (`delayed_counts`), since the delayed ability has no targets (they
    /// would be 0). Refused about another object, or when the same count is
    /// also used outside the delayed ability.
    fn delayed_target_counts(
        &mut self,
        effects: &[Sentence],
        about: usize,
    ) -> Result<(), CompileError> {
        use crate::ast::CountExpr as A;
        use antikythera_core::card::{CountExpr as C, Stat};
        fn uses(dbg: &str) -> Vec<usize> {
            let b = dbg.as_bytes();
            let mut out = Vec::new();
            for (at, _) in dbg.match_indices("Count(") {
                if at > 0 && b[at - 1].is_ascii_alphanumeric() {
                    continue;
                }
                let rest = &dbg[at + 6..];
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if !digits.is_empty() && rest[digits.len()..].starts_with(')') {
                    out.extend(digits.parse::<usize>());
                }
            }
            out
        }
        let inside = uses(&format!("{effects:?}"));
        if inside.is_empty() {
            return Ok(());
        }
        let all = uses(&format!("{:?}", self.card.abilities));
        for &i in &inside {
            let Some(c) = self.card.counts.get(i) else {
                continue;
            };
            let (n, stat) = match &c.expr {
                A::TargetStat { n, toughness, .. } => (
                    *n,
                    if *toughness {
                        Stat::Toughness
                    } else {
                        Stat::Power
                    },
                ),
                A::TargetManaValue { n, .. } => (*n, Stat::ManaValue),
                _ => continue,
            };
            if n != about {
                return self.err(
                    "a delayed ability reads a target's power, toughness, or mana value only of the target it is about (`delayed target 1: ... mana value of that target 1`)",
                );
            }
            if all.iter().filter(|j| **j == i).count() > inside.iter().filter(|j| **j == i).count()
            {
                return self.err(
                    "a count of a target's power, toughness, or mana value is read either inside a delayed ability or outside it, not both",
                );
            }
            self.delayed_counts.push((i, C::TriggerStat(stat)));
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // one step per header part
    fn card(&mut self) -> Result<antikythera_core::card::CardDef, CompileError> {
        let card = self.card;
        // "counters removed this way" is the X of a "Remove X counters"
        // cost (`CountExpr::X`): without one it would read 0 or another X.
        if card
            .counts
            .iter()
            .any(|c| {
                matches!(
                    c.expr,
                    crate::ast::CountExpr::RemovedThisWay(_) | crate::ast::CountExpr::Removed(_)
                )
            })
            && !card.abilities.iter().any(
                |a| matches!(a, Ability::Activated { cost, .. } if (cost.remove_x || cost.remove_all) && !cost.mana.has_x()),
            )
            // Or a removal of every counter of a kind as an effect ("Remove
            // all charge counters from this artifact. Add one mana of any
            // color for each charge counter removed this way.").
            && !format!("{:?}", card.abilities).contains("count: N(4294967295)")
            // ... worded "remove all of them" (Sarulf, Realm Eater).
            && !format!("{:?}", card.abilities).contains("RemoveAllWorded")
            // Or a chosen removal (`ChooseAct::RemoveCounter`), whose
            // counters removed are the resolution's X (Garnet, Princess of
            // Alexandria).
            && !format!("{:?}", card.abilities).contains("RemoveCounter(")
            // Or "Remove up to X counters from target permanent" (Hex
            // Parasite), X then the number removed.
            && !format!("{:?}", card.abilities).contains("up_to_x: true")
        {
            return self.err("`counters removed this way` needs a `remove X ... counters` cost");
        }
        // "the number of counters on it" in an instant or sorcery would
        // count the spell's own counters (none), not a target's ("Exile
        // target creature. You gain life equal to the number of counters
        // on it.", Flay Essence): refused rather than read as 0.
        if card.types.iter().any(|t| {
            matches!(
                t,
                antikythera_core::card::CardType::Instant
                    | antikythera_core::card::CardType::Sorcery
            )
        }) && card.counts.iter().any(|c| {
            matches!(
                c.expr,
                crate::ast::CountExpr::SourceAllCounters { it: true }
            )
        }) {
            return self
                .err("`counters on it` in an instant or sorcery counts the spell's own counters");
        }
        // A leveler's keywords after its first level symbol are that
        // level's (CR 711.2), not the card's.
        let unbanded = card
            .abilities
            .iter()
            .position(|a| matches!(a, Ability::LevelBand { .. }))
            .unwrap_or(card.abilities.len());
        let keywords =
            card.keywords
                .iter()
                .copied()
                .chain(card.abilities[..unbanded].iter().filter_map(|a| match a {
                    Ability::Keyword(k) => Some(*k),
                    _ => None,
                }));
        let protection = card
            .abilities
            .iter()
            .any(|a| matches!(a, Ability::Protection(_)))
            .then_some(antikythera_core::card::Keyword::ProtectionFromFilter);
        let evoke = card
            .abilities
            .iter()
            .any(|a| {
                matches!(
                    a,
                    Ability::Mechanic(
                        Mechanic::Evoke(_)
                            | Mechanic::KeywordCost(crate::ast::CostKeyword::Evoke, _)
                    )
                )
            })
            .then_some(antikythera_core::card::Keyword::Evoke);
        let hexproof_from = card
            .abilities
            .iter()
            .any(|a| matches!(a, Ability::HexproofFrom(_) | Ability::Untargetable { .. }))
            .then_some(antikythera_core::card::Keyword::HexproofFromFilter);
        let landwalk = card
            .abilities
            .iter()
            .any(|a| matches!(a, Ability::Landwalk(_)))
            .then_some(antikythera_core::card::Keyword::LandwalkFilter);
        let keywords = keywords
            .chain(protection)
            .chain(evoke)
            .chain(hexproof_from)
            .chain(landwalk);
        // "Stonework Packbeast is also a Cleric, Rogue, Warrior, and
        // Wizard.": the types apply in every zone, so they are the card's
        // own (its static ability adds them again on the battlefield).
        let mut subtypes: Vec<&str> = card.subtypes.iter().map(String::as_str).collect();
        for a in &card.abilities {
            if let Ability::Static {
                filter,
                mods,
                condition: None,
                ..
            } = a
                && render::also_subtypes(filter, mods).is_some()
            {
                for m in mods {
                    if let Mod::AddSubtype(x) = m
                        && !subtypes.contains(&x.as_str())
                    {
                        subtypes.push(x);
                    }
                }
            }
        }
        let mut b = Builder::new(
            card.display_name.as_deref().unwrap_or(&card.name),
            &card.cost.to_string(),
        )
        .supertypes(card.supertypes.iter().copied())
        .types(card.types.iter().copied())
        .subtypes(&subtypes)
        .keywords(keywords)
        .text(&render::oracle_text(card, self.lookup));
        if let Some((p, t)) = card.pt {
            b = b.pt(p, t);
        }
        let mut counts: Vec<antikythera_core::card::CountExpr> = card
            .counts
            .iter()
            .map(|c| self.count_expr(&c.expr))
            .collect();
        for (i, c) in card.counts.iter().enumerate() {
            if let crate::ast::CountExpr::Permanents(f) = &c.expr
                && f.they_control
                && f.that_player.is_none()
            {
                let mut g = f.clone();
                g.they_control = false;
                g.who = Some(Who::You);
                counts.push(self.count_expr(&crate::ast::CountExpr::Permanents(g)));
                if let (Ok(a), Ok(b)) = (u8::try_from(i), u8::try_from(counts.len() - 1)) {
                    self.they_twins.push((a, b));
                }
            }
        }
        // Colored mana a reduction takes off (`CardDef::less_colors`).
        let mut cond_costs = 0;
        let mut less_colors = false;
        let tally = |colors: &[antikythera_core::mana::Color]| {
            let mut n = [0u8; 5];
            for c in colors {
                n[*c as usize] = n[*c as usize].saturating_add(1);
            }
            n
        };
        // "You may activate each of those abilities only once each turn."
        if card.abilities.iter().any(|a| {
            matches!(unlabeled(a), Ability::Static { mods, .. }
                if mods.iter().any(|m| matches!(m, crate::ast::Mod::ActivatedOf { once: true, .. })))
        }) {
            b = b.granted_once();
        }
        for a in &card.abilities {
            match unlabeled(a) {
                Ability::SelfCost {
                    per,
                    times,
                    colors,
                    max,
                } => {
                    b = b.self_cost(antikythera_core::card::SelfCost {
                        per: *per,
                        times: *times,
                        max: *max,
                    });
                    if !colors.is_empty() {
                        if less_colors {
                            return self.err("one cost reduction with colored mana");
                        }
                        less_colors = true;
                        b = b.less_colors(tally(colors));
                    }
                }
                Ability::TargetCost {
                    delta,
                    filter,
                    colors,
                    ..
                } => {
                    let f = self.filter(filter);
                    b = b.target_cost(*delta, f);
                    if !colors.is_empty() {
                        b = b.target_cost_colors(
                            colors
                                .iter()
                                .fold(antikythera_core::mana::ColorSet::default(), |s, c| {
                                    s.with(*c)
                                }),
                        );
                    }
                }
                Ability::Uncounterable => {
                    b = b.uncounterable();
                }
                Ability::Uncopyable => {
                    b = b.uncopyable();
                }
                Ability::CastTargetTapped { .. } => {
                    b = b.cast_target_tapped();
                }
                Ability::XMaxPlayers => {
                    b = b.x_max_players();
                }
                Ability::AsTransforms(effects) => {
                    let e = self.sentences(effects)?;
                    b = b.as_transforms(e);
                }
                Ability::UncounterableIf {
                    cond,
                    unpreventable,
                } => {
                    let c = self.static_cond(cond);
                    let i = self.pool.intern_condition(c);
                    b = b.uncounterable_if(i, *unpreventable);
                }
                Ability::EquipDiscount { n, equipment } => {
                    b = if *equipment {
                        b.equipment_discount(*n)
                    } else {
                        b.equip_discount(*n)
                    };
                }
                Ability::CondCost {
                    delta,
                    cond,
                    colors,
                    ..
                } => {
                    let c = self.static_cond(cond);
                    let i = self.pool.intern_condition(c);
                    b = b.cond_cost(*delta, i);
                    cond_costs += 1;
                    // "This spell costs {2}{U} less to cast if ...": the
                    // first conditional reduction's colors.
                    if !colors.is_empty() {
                        if less_colors || cond_costs > 1 {
                            return self.err("one cost reduction with colored mana, the first");
                        }
                        less_colors = true;
                        b = b.less_colors(tally(colors));
                    }
                }
                Ability::Mechanic(Mechanic::Buyback(cost)) => {
                    b = b.buyback(cost.clone());
                }
                // "Buyback—Discard two cards." (Demonic Collusion).
                Ability::Mechanic(Mechanic::BuybackCost(cost))
                    if cost.discard > 0
                        && *cost
                            == (crate::ast::Cost {
                                discard: cost.discard,
                                order: cost.order.clone(),
                                ..crate::ast::Cost::default()
                            }) =>
                {
                    b = b.buyback_discard(u8::try_from(cost.discard).unwrap_or(u8::MAX));
                }
                Ability::Mechanic(Mechanic::BuybackCost(cost)) => {
                    let Some(crate::ast::SacCost::Filter(f)) = &cost.sacrifice else {
                        return self.err("a buyback cost other than mana sacrifices a permanent");
                    };
                    if !cost.mana.is_empty() || cost.life > 0 || cost.discard > 0 || cost.tap {
                        return self.err("a buyback cost other than mana sacrifices a permanent");
                    }
                    // "Buyback—Sacrifice three Islands." (Walk the Aeons):
                    // the engine sacrifices one permanent for buyback.
                    if cost.count > 1 || cost.sacrifice_any > 0 {
                        return self.err("a buyback cost sacrifices one permanent, not several");
                    }
                    let f = self.filter(f);
                    b = b.buyback_sacrifice(f);
                }
                Ability::Mechanic(Mechanic::KeywordCost(k, cost)) => {
                    use crate::ast::CostKeyword as K;
                    match k {
                        // CR 702.74a, 702.173a: the card's alternative
                        // cost (evoked: its "sacrifice it" trigger).
                        K::Evoke | K::Freerunning => {
                            if card.alt_cost.is_some()
                                || card.abilities.iter().any(|a| {
                                    matches!(
                                        a,
                                        Ability::Mechanic(
                                            Mechanic::Surge(_)
                                                | Mechanic::Spectacle(_)
                                                | Mechanic::Freerunning(_)
                                        )
                                    )
                                })
                            {
                                return self.err("two alternative costs of the card's own");
                            }
                            let condition = (*k == K::Freerunning).then(|| {
                                self.pool.note_freerunning();
                                self.pool.intern_condition(StaticCondition::happened(
                                    TurnEvent::AssassinDamage,
                                    TurnWho::You,
                                ))
                            });
                            b = b.alt_cost(antikythera_core::card::AltCost {
                                cost: self.cost(cost),
                                count: cost.count.max(1),
                                condition,
                                others_gain: 0,
                                evoke: *k == K::Evoke,
                            });
                        }
                        // An activated ability (`ability`).
                        K::Eternalize => {}
                        // CR 702.56a: "Replicate—Pay {E}{E}{E}."
                        K::Replicate => {
                            let energy_only = crate::ast::Cost {
                                energy: cost.energy,
                                order: cost.order.clone(),
                                ..crate::ast::Cost::default()
                            };
                            if *cost != energy_only || cost.energy == 0 {
                                return self.err("a replicate cost other than mana pays energy");
                            }
                            b = b.replicate_energy(u8::try_from(cost.energy).unwrap_or(u8::MAX));
                        }
                        // CR 702.42a, 702.120a: an additional cost with the
                        // modes.
                        K::Entwine | K::Escalate => {
                            if !cost.mana.is_empty() || cost.tap || cost.discard_x {
                                return self.err(
                                    "an entwine or escalate cost of mana and more: write the mana as the keyword's",
                                );
                            }
                            let modes = card.abilities.iter().find_map(|a| match a {
                                Ability::Modal(m) if *k == K::Entwine => Some(m.len()),
                                Ability::ModalOf(crate::ast::ModeHead::OneOrMore, m)
                                    if *k == K::Escalate =>
                                {
                                    Some(m.len())
                                }
                                _ => None,
                            });
                            let Some(modes) = modes else {
                                return self.err(
                                    "entwine on a `choose one` spell, escalate on a `choose one or more` spell",
                                );
                            };
                            let c = self.cost(cost);
                            b = b.mode_cost(antikythera_core::card::ModeCost::new(
                                &c,
                                *k == K::Entwine,
                                modes,
                            ));
                        }
                    }
                }
                Ability::Mechanic(Mechanic::MorphCost(cost)) => {
                    // "Morph—Return two Islands you control to their
                    // owner's hand." (Fathom Seer): the rest chosen as it
                    // is paid.
                    if cost.tap
                        || cost.discard_self
                        || cost.discard_x
                        || (cost.count > 1
                            && cost.chosen != antikythera_core::card::ChosenCost::Return)
                    {
                        return self.err("a morph cost may be mana, life, a discard, or a return");
                    }
                    let c = self.cost(cost);
                    b = b.morph_cost(c);
                }
                Ability::Mechanic(Mechanic::Evoke(cost)) => {
                    b = b.evoke(cost.clone());
                }
                Ability::Mechanic(Mechanic::Madness(cost)) => {
                    b = b.madness(cost.clone());
                }
                Ability::Mechanic(Mechanic::Mayhem(cost)) => {
                    b = b.mayhem(cost.clone());
                }
                Ability::Mechanic(Mechanic::Foretell(cost)) => {
                    b = b.foretell(cost.clone());
                }
                Ability::Mechanic(Mechanic::Plot(cost)) => {
                    b = b.plot(cost.clone());
                }
                Ability::Mechanic(Mechanic::Gift(kind)) => {
                    let effects = self.gift_effects(*kind)?;
                    b = b.gift(effects);
                }
                Ability::Spree(modes) => {
                    b = b.spree(modes.iter().map(|(c, _)| c.clone()).collect());
                }
                Ability::Tiered(modes) => {
                    b = b.tiered(modes.iter().map(|(c, _)| c.clone()).collect());
                }
                Ability::Mechanic(Mechanic::Sneak(cost)) => {
                    b = b.sneak(cost.clone());
                }
                Ability::Mechanic(Mechanic::Harmonize(cost)) => {
                    b = b.harmonize(cost.clone());
                }
                Ability::Mechanic(Mechanic::WebSlinging(cost)) => {
                    b = b.web_slinging(cost.clone());
                }
                Ability::Mechanic(Mechanic::Suspend(n, cost)) => {
                    b = b.suspend(*n, cost.clone());
                }
                Ability::Mechanic(Mechanic::Entwine(cost)) => {
                    b = b.entwine(cost.clone());
                }
                // CR 700.2: "If ..., choose both instead."
                Ability::ModalIf { may, cond, .. } => {
                    let c = self.static_cond(cond);
                    let cond = self.pool.intern_condition(c);
                    b = b.modes_if(antikythera_core::card::ModesIf { cond, must: !*may });
                }
                Ability::Mechanic(Mechanic::Escape(cost, n, _)) => {
                    b = b.escape(cost.clone(), *n);
                }
                Ability::Mechanic(Mechanic::Modular(n)) => {
                    b = b.modular(*n);
                }
                Ability::Mechanic(Mechanic::Graft(n)) => {
                    b = b.graft(*n);
                }
                Ability::Mechanic(Mechanic::Vanishing(n)) => {
                    b = b.vanishing(*n);
                }
                Ability::Mechanic(Mechanic::Fading(n)) => {
                    b = b.fading(*n);
                }
                // CR 702.120a: with two modes, choosing both pays the
                // escalate cost once: entwine's cost on the both-mode.
                Ability::Mechanic(Mechanic::Escalate(c)) => {
                    if card
                        .abilities
                        .iter()
                        .any(|a| matches!(a, Ability::ModalOf(crate::ast::ModeHead::OneOrMore, _)))
                    {
                        b = b.escalate(c.clone());
                    } else if card
                        .abilities
                        .iter()
                        .any(|a| matches!(a, Ability::ModalBoth(_)))
                    {
                        b = b.entwine(c.clone());
                    } else {
                        return self.err(
                            "escalate on a `choose one or both` or `choose one or more` spell",
                        );
                    }
                }
                // CR 702.76a: "You may cast this for its prowl cost if you
                // dealt combat damage to a player this turn with a [creature
                // of this card's creature types]."
                Ability::Mechanic(Mechanic::Prowl(c)) => {
                    if card.alt_cost.is_some() {
                        return self.err("prowl and an alternative cost of the card's own");
                    }
                    let types: Vec<antikythera_core::card::Subtype> =
                        card.subtypes.iter().map(|s| self.pool.subtype(s)).collect();
                    if types.is_empty() {
                        return self.err("prowl on a card without creature types");
                    }
                    self.pool.note_prowl(&types);
                    let cond = self
                        .pool
                        .intern_condition(StaticCondition::ProwlDamage(types));
                    b = b.prowl(c.clone(), cond);
                }
                Ability::Mechanic(Mechanic::Miracle(c)) => {
                    b = b.miracle(c.clone());
                }
                Ability::Mechanic(Mechanic::Emerge(c)) => {
                    if card.alt_cost.is_some() {
                        return self.err("emerge and an alternative cost of the card's own");
                    }
                    b = b.emerge(c.clone());
                }
                Ability::Mechanic(Mechanic::Offering(f)) => {
                    if card.alt_cost.is_some() {
                        return self.err("offering and an alternative cost of the card's own");
                    }
                    let quality = self.filter(f).who(Who::You);
                    b = b.offering(quality);
                }
                Ability::Mechanic(Mechanic::Blitz(c)) => {
                    if card.alt_cost.is_some() {
                        return self.err("blitz and an alternative cost of the card's own");
                    }
                    b = b.blitz(self.cost(c));
                }
                Ability::Mechanic(Mechanic::Prototype(c, p, t)) => {
                    if card.alt_cost.is_some() {
                        return self.err("prototype and an alternative cost of the card's own");
                    }
                    b = b.prototype(c.clone(), *p, *t);
                }
                Ability::Mechanic(Mechanic::Impending(n, cost)) => {
                    b = b.impending(*n, cost.clone());
                }
                Ability::Mechanic(Mechanic::Morph(cost)) => {
                    b = b.morph(cost.clone(), antikythera_core::card::MorphKind::Morph);
                }
                Ability::Mechanic(Mechanic::Megamorph(cost)) => {
                    b = b.morph(cost.clone(), antikythera_core::card::MorphKind::Megamorph);
                }
                Ability::Mechanic(Mechanic::Disguise(cost)) => {
                    b = b.morph(cost.clone(), antikythera_core::card::MorphKind::Disguise);
                }
                Ability::Mechanic(Mechanic::DisguiseLess(cost, times)) => {
                    b = b
                        .morph(cost.clone(), antikythera_core::card::MorphKind::Disguise)
                        .morph_less(antikythera_core::card::SelfCost {
                            per: 1,
                            times: *times,
                            max: 0,
                        });
                }
                Ability::Mechanic(Mechanic::Dash(cost)) => {
                    b = b.dash(cost.clone());
                }
                Ability::Mechanic(Mechanic::Warp(cost)) => {
                    b = b.warp(cost.clone());
                }
                Ability::Mechanic(Mechanic::WarpLife(cost, life)) => {
                    b = b
                        .warp(cost.clone())
                        .warp_life(u8::try_from(*life).unwrap_or(u8::MAX));
                }
                Ability::Mechanic(Mechanic::WarpGraveyard) => {
                    b = b.warp_graveyard();
                }
                Ability::Mechanic(Mechanic::BlitzGraveyard) => {
                    b = b.blitz_graveyard();
                }
                Ability::Mechanic(Mechanic::Overload(cost)) => {
                    b = b.overload(cost.clone());
                }
                Ability::Mechanic(Mechanic::Bestow(cost)) => {
                    b = b.bestow(cost.clone());
                }
                Ability::Mechanic(Mechanic::Mutate(cost)) => {
                    b = b.mutate(cost.clone());
                }
                Ability::Mechanic(Mechanic::MutateGraveyard) => {
                    b = b.mutate_graveyard();
                }
                Ability::Mechanic(Mechanic::Splice(cost)) => {
                    b = b.splice(antikythera_core::card::Cost {
                        mana: cost.clone(),
                        ..antikythera_core::card::Cost::default()
                    });
                }
                Ability::Mechanic(Mechanic::SpliceInstantSorcery(cost)) => {
                    b = b.splice_instant_sorcery(antikythera_core::card::Cost {
                        mana: cost.clone(),
                        ..antikythera_core::card::Cost::default()
                    });
                }
                Ability::Mechanic(Mechanic::SpliceCost(cost)) => {
                    if cost.tap
                        || cost.discard > 0
                        || cost.discard_self
                        || cost.discard_x
                        || matches!(cost.sacrifice, Some(SacCost::This))
                    {
                        return self.err(
                            "a splice cost may be mana, life, a chosen permanent, or cards exiled from the graveyard",
                        );
                    }
                    let c = self.cost(cost);
                    b = b.splice(c);
                }
                Ability::Mechanic(Mechanic::Offspring(cost)) => {
                    b = b.offspring(cost.clone());
                }
                Ability::Mechanic(Mechanic::Strive(cost) | Mechanic::StriveUnlabeled(cost)) => {
                    b = b.strive(cost.clone());
                }
                Ability::Mechanic(Mechanic::Bargain) => {
                    b = b.bargain();
                }
                Ability::Mechanic(Mechanic::Conspire) => {
                    b = b.conspire();
                }
                Ability::Mechanic(Mechanic::Compleated) => {
                    b = b.compleated();
                }
                Ability::Mechanic(Mechanic::Awaken(n, c)) => {
                    let Ok(n) = u8::try_from(*n) else {
                        return self.err("awaken is at most 255");
                    };
                    b = b.awaken(n, c.clone());
                }
                Ability::Mechanic(Mechanic::Storm) => {
                    b = b.storm();
                }
                Ability::Mechanic(Mechanic::Gravestorm) => {
                    b = b.gravestorm();
                }
                Ability::Mechanic(Mechanic::Multikicker(c)) => {
                    b = b.multikicker(c.clone());
                }
                Ability::Mechanic(Mechanic::Disturb(c)) => {
                    b = b.disturb(c.clone());
                }
                Ability::Mechanic(Mechanic::GraveyardExile) => {
                    b = b.graveyard_exile();
                }
                Ability::Mechanic(Mechanic::Replicate(c)) => {
                    b = b.replicate(c.clone());
                }
                Ability::Mechanic(Mechanic::Dredge(n)) => {
                    let Ok(n) = u8::try_from(*n) else {
                        return self.err("dredge is at most 255");
                    };
                    b = b.dredge(n);
                }
                Ability::Mechanic(Mechanic::Casualty(n)) => {
                    let Ok(n) = u8::try_from(*n) else {
                        return self.err("casualty is at most 255");
                    };
                    b = b.casualty(n);
                }
                Ability::Mechanic(Mechanic::Ripple(n)) => {
                    let Ok(n) = u8::try_from(*n) else {
                        return self.err("ripple is at most 255");
                    };
                    b = b.ripple(n);
                }
                Ability::Mechanic(Mechanic::Teamwork(n)) => {
                    let Ok(n) = u8::try_from(*n) else {
                        return self.err("teamwork is at most 255");
                    };
                    b = b.teamwork(n);
                }
                Ability::AuraStays => {
                    b = b.aura_stays();
                }
                Ability::Mechanic(Mechanic::Ascend) => {
                    b = b.marks(antikythera_core::card::Marks::ASCEND);
                }
                Ability::KeepsDamage => {
                    b = b.marks(antikythera_core::card::Marks::KEEPS_DAMAGE);
                }
                Ability::Mechanic(Mechanic::Storied) => {
                    b = b.marks(antikythera_core::card::Marks::STORIED);
                }
                Ability::Mechanic(Mechanic::StartYourEngines) => {
                    b = b.marks(antikythera_core::card::Marks::ENGINES);
                }
                Ability::Mechanic(Mechanic::BecomesDay) => {
                    b = b.marks(antikythera_core::card::Marks::BECOMES_DAY);
                }
                Ability::Mechanic(Mechanic::Daybound) => {
                    b = b.marks(antikythera_core::card::Marks::DAYBOUND);
                }
                Ability::Mechanic(Mechanic::Nightbound) => {
                    b = b.marks(antikythera_core::card::Marks::NIGHTBOUND);
                }
                Ability::Mechanic(Mechanic::Station) => {
                    // CR 702.184a: "equal to the tapped creature's power".
                    counts.push(antikythera_core::card::CountExpr::MovedStat {
                        verb: antikythera_core::card::ThisWay::Tapped,
                        stat: antikythera_core::card::Stat::Power,
                        greatest: false,
                        total: false,
                    });
                    self.station = u8::try_from(counts.len() - 1).ok();
                }
                Ability::Mechanic(Mechanic::BloodthirstX) => {
                    // CR 702.54c: "X is the damage dealt to your opponents
                    // this turn".
                    counts.push(antikythera_core::card::CountExpr::Happened(TurnCount::of(
                        TurnEvent::DamageTaken,
                        TurnWho::Opponents,
                    )));
                    self.sunburst = u8::try_from(counts.len() - 1).ok();
                }
                Ability::Mechanic(Mechanic::Sunburst | Mechanic::ModularSunburst) => {
                    // CR 702.44a: "for each color of mana spent to cast it".
                    counts.push(antikythera_core::card::CountExpr::SpentColors);
                    self.sunburst = u8::try_from(counts.len() - 1).ok();
                }
                Ability::Mechanic(Mechanic::Scavenge(_)) => {
                    // CR 702.97a: "equal to this card's power", as the card
                    // last existed in the graveyard.
                    counts.push(antikythera_core::card::CountExpr::SourcePower);
                    self.scavenge = u8::try_from(counts.len() - 1).ok();
                }
                // CR 702.133a: jump-start, "You may cast this card from your
                // graveyard by discarding a card in addition to paying its
                // other costs. Then exile this card." Flashback's casting
                // and exile, for the mana cost and a discard.
                Ability::Mechanic(Mechanic::JumpStart) => {
                    if card.flashback.is_some() {
                        return self.err("jump-start and flashback together");
                    }
                    b = b.flashback(antikythera_core::card::Cost {
                        mana: card.cost.clone(),
                        discard: 1,
                        ..antikythera_core::card::Cost::default()
                    });
                }
                // CR 702.81a: retrace, "You may cast this card from your
                // graveyard by discarding a land card in addition to paying
                // its other costs." (It isn't exiled.)
                // Beam me up: "You may cast this card from your graveyard
                // for [cost] if you also return a creature you control to
                // its owner's hand. Then exile this spell." Flashback's
                // casting and exile, the creature chosen as the cost is
                // paid.
                Ability::Mechanic(Mechanic::BeamMeUp(c)) => {
                    if card.flashback.is_some() {
                        return self.err("beam me up and flashback together");
                    }
                    if card.additional.is_some() || card.additional_or.is_some() {
                        return self.err("beam me up with an additional cost");
                    }
                    b = b.beam_me_up(c.clone());
                }
                Ability::Mechanic(Mechanic::Retrace) => {
                    if card.flashback.is_some() {
                        return self.err("retrace and flashback together");
                    }
                    let land = ObjFilter {
                        types: TypeSet::of([antikythera_core::card::CardType::Land]),
                        ..ObjFilter::default()
                    };
                    b = b.retrace(land);
                }
                // CR 702.117a: surge, "You may cast this spell for its surge
                // cost if you or a teammate has cast another spell this
                // turn." CR 702.137a: spectacle, "... rather than its mana
                // cost if an opponent lost life this turn."
                // CR 702.173a: freerunning, "You may pay [cost] rather than
                // pay this spell's mana cost if a player was dealt combat
                // damage this turn by a creature that, at the time it dealt
                // that damage, was an Assassin creature or a commander under
                // your control."
                Ability::Mechanic(
                    m @ (Mechanic::Surge(cost)
                    | Mechanic::Spectacle(cost)
                    | Mechanic::Freerunning(cost)),
                ) => {
                    if card.alt_cost.is_some() {
                        return self.err("two alternative costs of the card's own");
                    }
                    let cond = match m {
                        Mechanic::Surge(_) => cast_this_turn(ObjFilter::default(), 1, true),
                        Mechanic::Freerunning(_) => {
                            self.pool.note_freerunning();
                            StaticCondition::happened(TurnEvent::AssassinDamage, TurnWho::You)
                        }
                        _ => StaticCondition::happened(TurnEvent::LifeLost, TurnWho::Opponent),
                    };
                    let condition = Some(self.pool.intern_condition(cond));
                    b = b.alt_cost(antikythera_core::card::AltCost {
                        cost: antikythera_core::card::Cost {
                            mana: cost.clone(),
                            ..antikythera_core::card::Cost::default()
                        },
                        count: 1,
                        condition,
                        others_gain: 0,
                        evoke: false,
                    });
                }
                Ability::Mechanic(Mechanic::Extort) => {
                    // CR 702.101a: "you gain life equal to the total life
                    // lost this way".
                    counts.push(antikythera_core::card::CountExpr::LifeLostThisWay);
                    self.extort = u8::try_from(counts.len() - 1).ok();
                }
                Ability::Mechanic(Mechanic::Rampage(_)) if self.rampage.is_none() => {
                    // CR 702.23a: "for each creature blocking it beyond the
                    // first".
                    counts.push(antikythera_core::card::CountExpr::BlockingIt { beyond: 1 });
                    self.rampage = u8::try_from(counts.len() - 1).ok();
                }
                Ability::Affinity(f) => {
                    let f = self.filter(f).who(antikythera_core::card::Who::You);
                    counts.push(antikythera_core::card::CountExpr::Permanents(f));
                    let i = u8::try_from(counts.len() - 1).expect("few counts");
                    b = b.self_cost(antikythera_core::card::SelfCost {
                        per: 1,
                        times: Num::Count(i),
                        max: 0,
                    });
                }
                _ => {}
            }
        }
        self.counts_len = counts.len();
        if !counts.is_empty() {
            b = b.counts(counts);
        }
        if let Some(n) = card.loyalty {
            b = b.loyalty(n);
        }
        // CR 701.15: "enchanted creature is goaded".
        if card
            .abilities
            .iter()
            .any(|a| matches!(a, Ability::Static { mods, .. } if mods.contains(&Mod::Goaded)))
        {
            b = b.goads();
        }
        if let Some(n) = card.defense {
            b = b.defense(n);
        }
        if let Some(colors) = &card.color_indicator {
            b = b.color_indicator(colors.iter().copied());
        } else if let Some(colors) = card.abilities.iter().find_map(|a| match a {
            Ability::Static { filter, mods, .. } if filter.relation == Relation::This => {
                mods.iter().find_map(|m| match m {
                    Mod::CdaColors(cs) => Some(cs),
                    _ => None,
                })
            }
            _ => None,
        }) {
            // CR 604.3: a color-defining ability functions in every zone
            // ("Ghostfire is colorless." on the stack), so it is the
            // object's color everywhere, as a color indicator would be
            // (CR 204); on the battlefield its static applies too.
            b = b.color_indicator(colors.iter().copied());
        }
        match card.kind {
            Kind::Token => b = b.token(),
            Kind::Emblem => b = b.emblem(),
            Kind::Card => {}
        }
        if [&card.additional, &card.additional_or, &card.optional_cost]
            .into_iter()
            .flatten()
            .any(|c| c.discard_exile)
        {
            return self.err("`exile ... from hand` is only an alternative cost");
        }
        if let Some(cost) = &card.additional {
            b = b.additional_cost(self.cost(cost));
        }
        if let Some(cost) = &card.additional_or {
            b = b.additional_or(self.cost(cost));
        } else if card
            .additional
            .as_ref()
            .and_then(|c| c.behold.as_ref())
            .is_some_and(|b| b.optional)
        {
            // "you may behold a Dragon": an optional additional cost, the
            // other of two costs being nothing (CR 601.2b).
            b = b.additional_or(CoreCost::default());
        }
        if let Some((f, n)) = &card.hand_exile_less {
            let f = self.filter(f);
            b = b.hand_exile_less(f, *n);
        }
        if let Some(cost) = &card.optional_cost {
            let mut c = self.cost(cost);
            // "you may sacrifice an artifact" (Voltage Surge): the permanent
            // chosen as the cost is paid (`Cost::sac_also`), as no choice
            // comes with the cast.
            if let Some(antikythera_core::card::SacCost::Filter(f)) = c.sacrifice.take() {
                c.sac_also = Some(Box::new(vec![f]));
            }
            b = b.optional_cost(c);
        }
        if let Some(a) = &card.alt_cost {
            // Cards from the hand only as exiled ones ("exile a blue card
            // from your hand"); a discard there isn't paid.
            if a.cost.conditions.len() > 1
                || a.cost.tap
                || (a.cost.discard > 0 && !a.cost.discard_exile)
            {
                return self.err("an alternative cost is mana and one kind of permanent");
            }
            let condition = match a.cost.conditions.first() {
                Some(c) => {
                    let c = self.static_cond(c);
                    Some(self.pool.intern_condition(c))
                }
                None => None,
            };
            b = b.alt_cost(antikythera_core::card::AltCost {
                cost: self.cost(&a.cost),
                count: a.count,
                condition,
                others_gain: a.others_gain,
                evoke: false,
            });
        }
        // "... as though it had flash if you pay {2} more to cast it": the
        // {2} too, while a sorcery couldn't be cast.
        if let Some(StaticCond::FlashPay(n)) = &card.flash_if {
            let c = self.static_cond(&StaticCond::FlashPay(*n));
            b = b.cond_cost(i32::from(*n), self.pool.intern_condition(c));
        }
        if let Some(c) = &card.flash_if {
            // "... if you behold a Dragon as an additional cost": castable
            // so while a Dragon could be beheld, and then beheld.
            let c = if *c == StaticCond::FlashBehold {
                let Some(bh) = card.additional.as_ref().and_then(|c| c.behold.as_ref()) else {
                    return self
                        .err("`flash if behold cost` needs `additional cost may behold ...`");
                };
                b = b.flash_with_additional();
                let f = self.filter(&bh.filter);
                StaticCondition::Or(
                    Box::new(StaticCondition::YouControl {
                        filter: f.clone(),
                        at_least: 1,
                    }),
                    Box::new(StaticCondition::Not(Box::new(
                        StaticCondition::NoCardInHand(f),
                    ))),
                )
            } else {
                self.static_cond(c)
            };
            b = b.flash_if(self.pool.intern_condition(c));
        }
        if let Some((ks, c)) = &card.keywords_if {
            let c = self.static_cond(c);
            b = b.keywords_if(
                KeywordSet::of(ks.iter().copied()),
                self.pool.intern_condition(c),
            );
        }
        if card.flash_cleanup {
            b = b.flash_cleanup();
        }
        if card.opponent_discard_enters {
            b = b.opponent_discard_enters();
        }
        if card.opponent_discard_counters > 0 {
            b = b.opponent_discard_counters(card.opponent_discard_counters);
        }
        // "secretly choose ..." (A Killer Among Us): the kept choice is
        // hidden.
        if format!("{:?}", card.abilities).contains("ChooseSecretly(") {
            b = b.secret_choice();
        }
        if let Some(n) = card.unkicked_targets {
            b = b.unkicked_targets(u8::try_from(n).unwrap_or(u8::MAX));
        }
        if let Some(n) = card.kicked_drops {
            b = b.kicked_drops(u8::try_from(n).unwrap_or(u8::MAX));
        }
        if let Some(c) = &card.cast_only {
            let c = self.static_cond(c);
            b = b.cast_only(self.pool.intern_condition(c));
        } else if card
            .supertypes
            .contains(&antikythera_core::card::Supertype::Legendary)
            && card.types.iter().any(|t| {
                matches!(
                    t,
                    antikythera_core::card::CardType::Instant
                        | antikythera_core::card::CardType::Sorcery
                )
            })
        {
            // CR 205.4e: a legendary instant or sorcery can be cast only
            // while its caster controls a legendary creature or a
            // legendary planeswalker.
            let legend = |t: antikythera_core::card::CardType| StaticCondition::YouControl {
                filter: ObjFilter {
                    types: TypeSet::of([t]),
                    supertypes: SupertypeSet::of([antikythera_core::card::Supertype::Legendary]),
                    ..ObjFilter::default()
                },
                at_least: 1,
            };
            let c = StaticCondition::Or(
                Box::new(legend(antikythera_core::card::CardType::Creature)),
                Box::new(legend(antikythera_core::card::CardType::Planeswalker)),
            );
            b = b.cast_only(self.pool.intern_condition(c));
        }
        if let Some(k) = &card.kicker {
            b = b.kicker(k.clone());
        }
        if let Some(k) = &card.kicker2 {
            b = b.kicker2(k.clone());
        }
        if let Some(c) = &card.kicker_cost {
            if card.additional.is_some() || card.kicker.is_some() || c.tap {
                return self.err(
                    "a kicker cost other than mana has no {T}, and the card no additional cost",
                );
            }
            let c = self.cost(c);
            b = b.kicker_cost(c);
        }
        if let Some(n) = card.kicker_targets {
            b = b.kicker_targets(n);
        }
        if let Some(fb) = &card.flashback {
            // "Flashback—Sacrifice three creatures.", "Flashback—Tap three
            // untapped white creatures you control." settle the permanent
            // the way an additional cost does, so not alongside one.
            // "Flashback—{1}{U/R}{U/R}, Discard a card." (Twinned Vision):
            // the card discarded is chosen as a graveyard cast's is.
            // "Flashback—{R}{R}, Discard X cards." (Conflagrate): X is the
            // spell's, announced as it is cast (CR 601.2b).
            if fb.tap
                || fb.discard_self
                || fb.discard > 1
                || (fb.discard_x && (fb.discard_filter.is_some() || fb.sacrifice.is_some()))
                || fb.discard_random
            {
                return self.err(
                    "a flashback cost may only be mana, life, a discarded card, and a chosen permanent",
                );
            }
            if (fb.discard > 0 || fb.discard_x)
                && (fb.sacrifice.is_some()
                    || card.additional.is_some()
                    || card.additional_or.is_some())
            {
                return self.err("a flashback cost discarding a card with another chosen cost");
            }
            if fb.sacrifice.is_some() && (card.additional.is_some() || card.additional_or.is_some())
            {
                return self.err("a flashback cost choosing a permanent with an additional cost");
            }
            b = b.flashback(self.cost(fb));
        }
        if let Some(n) = &card.graveyard_alias {
            b = b.graveyard_alias(n.clone());
        }
        if card.exile_cast {
            b = b.exile_cast();
        }
        // CR 601.3: "You may cast this card from your graveyard ...".
        if let Some(g) = &card.graveyard_cast {
            if card.flashback.is_some() {
                return self.err("casting from the graveyard and flashback together");
            }
            let mut cost = g.extra.as_ref().map(|c| self.cost(c)).unwrap_or_default();
            if g.extra
                .as_ref()
                .is_some_and(|c| c.discard_self || c.tap || !c.mana.is_empty())
            {
                return self.err("an added graveyard-cast cost is life, discards, and a sacrifice");
            }
            cost.mana = g.mana.clone().unwrap_or_else(|| card.cost.clone());
            let condition = if g.max_speed {
                Some(self.pool.intern_condition(StaticCondition::MaxSpeed))
            } else {
                match &g.cond {
                    Some(c) => {
                        let c = self.static_cond(c);
                        Some(self.pool.intern_condition(c))
                    }
                    None => None,
                }
            };
            if let Some((per, times)) = g.more {
                b = b.grave_more(per, times);
            }
            b = b.graveyard_cast(
                cost,
                antikythera_core::card::GraveyardCast {
                    condition,
                    as_long_as: g.as_long_as,
                    max_speed: g.max_speed,
                    alt_mana: g.mana.is_some(),
                    counter: g.counter,
                    exile: g.exile,
                },
            );
        }
        self.groups = Vec::new();
        self.implied = Vec::new();
        // A group naming a kicked spell's own player target ("for each
        // creature target opponent controls" after "If this spell was
        // kicked, instead", Mirror Universe Intrusion) reads it where the
        // kicked spell has it (`target_index`).
        let outer_kicked = std::mem::replace(&mut self.tmap.kicked, card.kicked_drops);
        for g in &card.groups {
            let f = self.filter(g);
            let id = self.pool.intern_filter(f);
            self.groups.push(id);
            let implied = g
                .chosen
                .and_then(crate::ast::OfChosen::implied)
                .map(|k| self.choice_kind(&k));
            self.implied.push(implied);
        }
        self.tmap.kicked = outer_kicked;
        // CR 702.91a: battle cry's "each other attacking creature".
        if card
            .abilities
            .iter()
            .any(|a| matches!(a, Ability::Mechanic(Mechanic::BattleCry)))
        {
            let f = self.filter(&crate::ast::Filter {
                types: vec![antikythera_core::card::CardType::Creature],
                attacking: true,
                relation: antikythera_core::card::Relation::Other,
                ..crate::ast::Filter::default()
            });
            let id = self.pool.intern_filter(f);
            self.groups.push(id);
            self.implied.push(None);
            self.battle_cry = u16::try_from(self.groups.len() - 1).ok();
        }
        let spells = card
            .abilities
            .iter()
            // `label "Revolt" spell: ...` counts too (it never resolved as
            // a second spell paragraph).
            .map(|a| match a {
                Ability::Labeled { ability, .. } => &**ability,
                a => a,
            })
            .filter(|a| {
                matches!(
                    a,
                    Ability::Spell { .. }
                        | Ability::Modal(_)
                        | Ability::ModalBoth(_)
                        | Ability::ModalTwo(_)
                        | Ability::ModalOf(..)
                        | Ability::ModalIf { .. }
                        | Ability::Spree(_)
                        | Ability::Tiered(_)
                        | Ability::Pawprint { .. }
                )
            })
            .count();
        if spells > 1 {
            return self.err(
                "more than one `spell`/`choose one`; put the paragraphs in one `spell { }` block",
            );
        }
        // CR 711.2: the level symbol the abilities being compiled follow.
        let mut band: Option<StaticCond> = None;
        // CR 702.55: haunt's abilities.
        let (mut haunted, mut haunt_spell) = (None, None);
        let has_haunt = card
            .abilities
            .iter()
            .any(|a| matches!(a, Ability::Mechanic(Mechanic::Haunt)));
        // CR 721.2b: the P/T box is in the last striation. When that one
        // holds an ability rather than keywords ("12+ | Artifact creatures
        // you control have flying.", Borg Cube), it still makes the
        // Spacecraft a creature at that many charge counters (a keyword
        // level does so itself).
        if card.pt.is_some() {
            let top = card
                .abilities
                .iter()
                .filter_map(|a| match a {
                    Ability::StationAbility { n, .. } => Some((*n, false)),
                    Ability::StationLevel { n, .. } => Some((*n, true)),
                    _ => None,
                })
                .max_by_key(|(n, keywords)| (*n, *keywords));
            if let Some((n, false)) = top {
                let creature = self.ability(&Ability::Static {
                    filter: crate::ast::Filter::this(),
                    mods: vec![Mod::AddTypes(vec![
                        antikythera_core::card::CardType::Creature,
                    ])],
                    condition: Some(StaticCond::SourceCounters {
                        kind: antikythera_core::card::CounterKind::Charge,
                        n,
                        at_least: true,
                    }),
                    cond_first: false,
                    cond_if: false,
                    instead: false,
                    otherwise: Vec::new(),
                })?;
                b = b.ability(creature);
            }
        }
        for a in &card.abilities {
            // CR 702.55a: "When this creature dies, exile it haunting
            // target creature." ("When this spell card is put into a
            // graveyard after resolving" on an instant or sorcery, which
            // the engine triggers itself).
            // CR 702.151a: "[Cost]: Attach this permanent to another
            // target creature you control. Activate only as a sorcery." and
            // "[Cost]: Unattach this permanent. Activate only if this
            // permanent is attached to a creature and only as a sorcery.";
            // 702.151b: attached, it isn't a creature.
            // CR 702.148a: "You may cast this spell for [cost]. If you do,
            // remove the words in square brackets."
            if let Ability::Mechanic(Mechanic::Cleave(c, spell)) = a {
                if card.alt_cost.is_some() {
                    return self.err("cleave and an alternative cost of the card's own");
                }
                let cleaved = self.ability(spell)?;
                b = b.cleave(c.clone(), cleaved);
                continue;
            }
            // CR 614.12: "As this creature enters, it becomes your choice
            // of ...": a named choice as it enters, and for each choice
            // a static ability of the permanent's while it was chosen.
            if let Ability::BecomesChoice { forms, coin, .. } = a {
                let n = u8::try_from(forms.len()).unwrap_or(u8::MAX);
                b = b.ability(AbilityDef::AsEntersChoose(if *coin {
                    antikythera_core::card::ChoiceKind::Coin
                } else {
                    antikythera_core::card::ChoiceKind::Named(n)
                }));
                for (i, f) in forms.iter().enumerate() {
                    let mut mods = vec![crate::ast::Mod::SetPt {
                        power: antikythera_core::card::PtValue::Fixed(f.power),
                        toughness: antikythera_core::card::PtValue::Fixed(f.toughness),
                    }];
                    if !f.types.is_empty() {
                        mods.push(crate::ast::Mod::AddTypes(f.types.clone()));
                    }
                    for s in &f.subtypes {
                        mods.push(crate::ast::Mod::AddSubtype(s.clone()));
                    }
                    if !f.keywords.is_empty() {
                        mods.push(crate::ast::Mod::AddKeywords(f.keywords.clone()));
                    }
                    let st = Ability::Static {
                        filter: crate::ast::Filter::this(),
                        mods,
                        condition: None,
                        cond_first: false,
                        cond_if: false,
                        instead: false,
                        otherwise: Vec::new(),
                    };
                    let st = self.ability(&st)?;
                    b = b.ability(self.while_holds(
                        st,
                        StaticCondition::Chose(u8::try_from(i).unwrap_or(u8::MAX)),
                        "a choice",
                    )?);
                }
                continue;
            }
            if let Ability::Mechanic(Mechanic::Reconfigure(c)) = a {
                let attached = StaticCondition::AttachedIs(ObjFilter {
                    types: TypeSet::of([antikythera_core::card::CardType::Creature]),
                    ..ObjFilter::default()
                });
                let cost = Cost {
                    mana: c.clone(),
                    sorcery: true,
                    ..Default::default()
                };
                let attach = Ability::Activated {
                    cost: cost.clone(),
                    targets: vec![Target::Filter(crate::ast::Filter {
                        who: Some(Who::You),
                        types: vec![antikythera_core::card::CardType::Creature],
                        relation: antikythera_core::card::Relation::Other,
                        ..Default::default()
                    })],
                    effects: vec![Sentence::new(vec![crate::ast::Effect::Attach {
                        what: Recipient::Source,
                        to: Recipient::Target(0),
                    }])],
                    equip: true,
                    cycling: false,
                };
                b = b.ability(self.ability(&attach)?);
                let unattach = Ability::Activated {
                    cost,
                    targets: Vec::new(),
                    effects: vec![Sentence::new(vec![crate::ast::Effect::Unattach {
                        what: Recipient::Source,
                    }])],
                    equip: false,
                    cycling: false,
                };
                let mut unattach = self.ability(&unattach)?;
                if let AbilityDef::Activated(aa) = &mut unattach {
                    aa.conditions.push(attached.clone());
                }
                b = b.ability(unattach);
                b = b.ability(AbilityDef::Static(StaticAbility {
                    affected: ObjFilter::this(),
                    parts: vec![Modification::SetTypes(TypeSet::of(
                        card.types
                            .iter()
                            .copied()
                            .filter(|t| *t != antikythera_core::card::CardType::Creature),
                    ))],
                    condition: Some(attached),
                }));
                b = b.reconfigure();
                continue;
            }
            // CR 702.72a: "When this permanent enters, sacrifice it unless
            // you exile another [object] you control" and "When this
            // permanent leaves the battlefield, return the exiled card to
            // the battlefield under its owner's control."
            // CR 702.155a.
            if let Ability::Mechanic(Mechanic::ReadAhead) = a {
                if !card.subtypes.iter().any(|s| s == "Saga") {
                    return self.err("read ahead on a card that isn't a Saga");
                }
                b = b.read_ahead();
                continue;
            }
            if let Ability::Mechanic(Mechanic::Champion(f)) = a {
                let mut filter = self.filter(f).who(Who::You);
                filter.relation = antikythera_core::card::Relation::Other;
                b = b.ability(AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::Enters(CoreTriggerObj::This),
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![CoreEffect::Champion(filter)],
                }));
                let mut cards = crate::parse(CHAMPION_RETURN).expect("champion's return parses");
                let back = cards.remove(0).abilities.remove(0);
                b = b.ability(self.ability(&back)?);
                continue;
            }
            if let Ability::Mechanic(Mechanic::Haunt) = a {
                let exile = AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::Dies(CoreTriggerObj::This),
                    condition: None,
                    targets: vec![TargetSpec::Creature],
                    effects: vec![CoreEffect::ExileHaunting],
                });
                if card.types.iter().any(|t| {
                    matches!(
                        t,
                        antikythera_core::card::CardType::Instant
                            | antikythera_core::card::CardType::Sorcery
                    )
                }) {
                    haunt_spell = Some(self.pool.register_ability(exile));
                } else {
                    b = b.ability(exile);
                }
                continue;
            }
            // "This creature has flying as long as a card exiled with it has
            // flying. The same is true for ..." (Urborg Scavengers): the
            // keywords among those the cards it exiled have.
            if let Ability::Static {
                filter,
                mods,
                condition: Some(StaticCond::ExiledWithSameKeyword),
                ..
            } = a
            {
                let mut ks = Vec::new();
                for m in mods {
                    let Mod::AddKeywords(k) = m else {
                        return self.err("`exiled with this has same` takes `has <keyword>` parts");
                    };
                    ks.extend(k.iter().copied());
                }
                let mut one = self.ability(&Ability::Static {
                    filter: filter.clone(),
                    mods: vec![Mod::AddKeywords(ks.clone())],
                    condition: None,
                    cond_first: false,
                    cond_if: false,
                    instead: false,
                    otherwise: Vec::new(),
                })?;
                if let AbilityDef::Static(sa) = &mut one {
                    sa.parts = vec![antikythera_core::card::Modification::ExiledKeywords(
                        antikythera_core::card::KeywordSet::of(ks),
                    )];
                }
                b = b.ability(one);
                continue;
            }
            // CR 702.55b-c: "When the creature it haunts dies, ...": a
            // delayed trigger about the haunted creature once the card is
            // exiled haunting it; "When this creature enters or the
            // creature it haunts dies" is also the creature's own enters
            // trigger.
            if let Ability::Triggered {
                trigger,
                condition,
                targets,
                effects,
                from_graveyard,
                from_exile,
                limit,
            } = a
                && let Some(enters) = match trigger {
                    crate::ast::Trigger::HauntedDies => Some(None),
                    crate::ast::Trigger::Or { first, second, .. }
                        if **second == crate::ast::Trigger::HauntedDies =>
                    {
                        Some(Some((**first).clone()))
                    }
                    _ => None,
                }
            {
                if !has_haunt {
                    return self.err("`when haunted dies` on a card without `haunt`");
                }
                let with = |trigger: crate::ast::Trigger| Ability::Triggered {
                    trigger,
                    condition: condition.clone(),
                    targets: targets.clone(),
                    effects: effects.clone(),
                    from_graveyard: *from_graveyard,
                    from_exile: *from_exile,
                    limit: *limit,
                };
                let dies = self.ability(&with(crate::ast::Trigger::Dies(
                    crate::ast::TriggerObj::This,
                )))?;
                haunted = Some(self.pool.register_ability(dies));
                if let Some(first) = enters {
                    b = b.ability(self.ability(&with(first))?);
                }
                continue;
            }
            if let Ability::LevelBand { min, max, pt } = a {
                let at_least = StaticCond::SourceCounters {
                    kind: antikythera_core::card::CounterKind::Level,
                    n: *min,
                    at_least: true,
                };
                let cond = match max {
                    Some(m) => StaticCond::And(
                        Box::new(at_least),
                        Box::new(StaticCond::SourceCounters {
                            kind: antikythera_core::card::CounterKind::Level,
                            n: *m,
                            at_least: false,
                        }),
                    ),
                    None => at_least,
                };
                // CR 711.2a-b: "it has base power and toughness [P/T]".
                let set = Ability::Static {
                    filter: crate::ast::Filter::this(),
                    mods: vec![Mod::SetPt {
                        power: antikythera_core::card::PtValue::Fixed(pt.0),
                        toughness: antikythera_core::card::PtValue::Fixed(pt.1),
                    }],
                    condition: Some(cond.clone()),
                    cond_first: false,
                    cond_if: false,
                    instead: false,
                    otherwise: Vec::new(),
                };
                b = b.ability(self.ability(&set)?);
                band = Some(cond);
                continue;
            }
            if let Some(cond) = &band {
                // "and has [abilities]": a keyword of the level.
                let compiled = if let Ability::Keyword(k) = a {
                    self.ability(&Ability::Static {
                        filter: crate::ast::Filter::this(),
                        mods: vec![Mod::AddKeywords(vec![*k])],
                        condition: Some(cond.clone()),
                        cond_first: false,
                        cond_if: false,
                        instead: false,
                        otherwise: Vec::new(),
                    })?
                } else {
                    let compiled = self.ability(a)?;
                    if matches!(
                        compiled,
                        AbilityDef::Static(_) | AbilityDef::Activated(_) | AbilityDef::Triggered(_)
                    ) {
                        let c = self.static_cond(cond);
                        self.while_holds(compiled, c, "a level symbol")?
                    } else {
                        // A blocking restriction, protection, and the like:
                        // granted to itself while the level holds.
                        self.ability(&Ability::Static {
                            filter: crate::ast::Filter::this(),
                            mods: vec![Mod::AddAbility(Box::new(a.clone()))],
                            condition: Some(cond.clone()),
                            cond_first: false,
                            cond_if: false,
                            instead: false,
                            otherwise: Vec::new(),
                        })?
                    }
                };
                b = b.ability(compiled);
                continue;
            }
            // "When you do, exile that card." (Superior Spider-Man): the
            // reflexive ability the engine triggers once the copy has
            // entered (CR 603.12), about the card copied.
            if let Ability::EntersAsCopy(_, way) = unlabeled(a)
                && way.exile_copied
            {
                b = b.ability(AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::Reflexive,
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![CoreEffect::Exile {
                        what: CoreRecipient::TriggeringObject,
                    }],
                }));
            }
            // CR 702.152a: blitz's "When this creature dies, draw a
            // card.", the creature's while its blitz cost was paid.
            if let Ability::Mechanic(Mechanic::Blitz(_)) = a {
                let dies = Ability::Triggered {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: crate::ast::Trigger::Dies(crate::ast::TriggerObj::This),
                    condition: Some(crate::ast::TrigCond::Core(
                        antikythera_core::card::Condition::Blitzed,
                    )),
                    targets: Vec::new(),
                    effects: vec![Sentence::new(vec![crate::ast::Effect::DrawCards {
                        count: Num::N(1),
                        who: None,
                    }])],
                };
                b = b.ability(self.ability(&dies)?);
            }
            // CR 702.174b: an instant's or sorcery's gift happens as it
            // resolves; a permanent's is a triggered ability.
            if matches!(unlabeled(a), Ability::Mechanic(Mechanic::Gift(_)))
                && card.types.iter().any(|t| {
                    matches!(
                        t,
                        antikythera_core::card::CardType::Instant
                            | antikythera_core::card::CardType::Sorcery
                    )
                })
            {
                continue;
            }
            if matches!(
                unlabeled(a),
                Ability::Keyword(_)
                    | Ability::DeckAnyNumber
                    | Ability::DeckUpTo(_)
                    | Ability::Companion(_)
                    | Ability::KeepsDamage
                    | Ability::Uncounterable
                    | Ability::Uncopyable
                    | Ability::CastTargetTapped { .. }
                    | Ability::XMaxPlayers
                    | Ability::AsTransforms(_)
                    | Ability::UncounterableIf { .. }
                    | Ability::EquipDiscount { .. }
                    | Ability::AuraStays
                    | Ability::TwoPlayer(_)
                    | Ability::SelfCost { .. }
                    | Ability::TargetCost { .. }
                    | Ability::CondCost { .. }
                    | Ability::Affinity(_)
                    | Ability::Mechanic(
                        Mechanic::Buyback(_)
                            | Mechanic::BuybackCost(_)
                            | Mechanic::KeywordCost(
                                crate::ast::CostKeyword::Evoke
                                    | crate::ast::CostKeyword::Entwine
                                    | crate::ast::CostKeyword::Escalate
                                    | crate::ast::CostKeyword::Freerunning
                                    | crate::ast::CostKeyword::Replicate,
                                _,
                            )
                            | Mechanic::MorphCost(_)
                            | Mechanic::Evoke(_)
                            | Mechanic::Madness(_)
                            | Mechanic::Mayhem(_)
                            | Mechanic::Foretell(_)
                            | Mechanic::Plot(_)
                            | Mechanic::Sneak(_)
                            | Mechanic::Harmonize(_)
                            | Mechanic::WebSlinging(_)
                            | Mechanic::Suspend(..)
                            | Mechanic::Entwine(_)
                            | Mechanic::Escape(..)
                            | Mechanic::Morph(_)
                            | Mechanic::Megamorph(_)
                            | Mechanic::Disguise(_)
                            | Mechanic::DisguiseLess(..)
                            | Mechanic::Dash(_)
                            | Mechanic::Warp(_)
                            | Mechanic::WarpLife(..)
                            | Mechanic::WarpGraveyard
                            | Mechanic::BlitzGraveyard
                            | Mechanic::Bestow(_)
                            | Mechanic::Mutate(_)
                            | Mechanic::MutateGraveyard
                            | Mechanic::Overload(_)
                            | Mechanic::Splice(_)
                            | Mechanic::SpliceCost(_)
                            | Mechanic::SpliceInstantSorcery(_)
                            | Mechanic::Bargain
                            | Mechanic::Conspire
                            | Mechanic::Compleated
                            | Mechanic::Casualty(_)
                            | Mechanic::Dredge(_)
                            | Mechanic::Storm
                            | Mechanic::Gravestorm
                            | Mechanic::Awaken(..)
                            | Mechanic::Assist
                            | Mechanic::Myriad
                            | Mechanic::Prototype(..)
                            | Mechanic::Blitz(_)
                            | Mechanic::Escalate(_)
                            | Mechanic::Prowl(_)
                            | Mechanic::Miracle(_)
                            | Mechanic::Emerge(_)
                            | Mechanic::Offering(_)
                            | Mechanic::Replicate(_)
                            | Mechanic::Multikicker(_)
                            | Mechanic::Disturb(_)
                            | Mechanic::GraveyardExile
                            | Mechanic::Teamwork(_)
                            | Mechanic::Ripple(_)
                            | Mechanic::Strive(_)
                            | Mechanic::StriveUnlabeled(_)
                            | Mechanic::Ascend
                            | Mechanic::Storied
                            | Mechanic::StartYourEngines
                            | Mechanic::BecomesDay
                            | Mechanic::Daybound
                            | Mechanic::Nightbound
                            | Mechanic::Retrace
                            | Mechanic::JumpStart
                            | Mechanic::BeamMeUp(_)
                            | Mechanic::Surge(_)
                            | Mechanic::Freerunning(_)
                            | Mechanic::Spectacle(_)
                    )
            ) {
                continue;
            }
            let compiled = self.ability(a)?;
            if compiled.names_granter() {
                return self.err(
                    "`granter` names the Aura or Equipment granting a quoted ability: only in `static enchanted: has ability { ... }`",
                );
            }
            b = b.ability(compiled);
            // "... and abilities your opponents activate cost {1} more to
            // activate unless they're mana abilities" (Tithe Taker): a
            // second ability, the activation tax, under the same condition.
            if let Ability::CostChange {
                generic,
                cond,
                and_abilities: true,
                ..
            } = a
            {
                let tax = self.ability(&Ability::ActivationCost {
                    sources: crate::ast::ActivationSources::Any,
                    by: u8::try_from(*generic).unwrap_or(u8::MAX),
                    more: true,
                    min_one: false,
                    class: antikythera_core::card::AbilityClass::NonMana,
                    activator: Some(antikythera_core::card::RulePlayers::Opponents),
                    per: None,
                    pay: false,
                })?;
                let tax = match (tax, cond) {
                    (AbilityDef::PlayerStatic { kind, .. }, Some(c)) => {
                        let c = self.static_cond(c);
                        AbilityDef::PlayerStatic {
                            kind,
                            condition: Some(self.pool.intern_condition(c)),
                        }
                    }
                    (t, _) => t,
                };
                b = b.ability(tax);
            }
            // "Otherwise, it gets -2/-2." (CR 611.3a): a second static
            // ability on the same objects while the condition doesn't hold.
            if let Ability::Static {
                filter,
                condition: Some(c),
                otherwise,
                ..
            } = a
                && !otherwise.is_empty()
            {
                b = b.ability(self.ability(&Ability::Static {
                    filter: filter.clone(),
                    mods: otherwise.clone(),
                    condition: Some(StaticCond::Not(Box::new(c.clone()))),
                    cond_first: false,
                    cond_if: false,
                    instead: false,
                    otherwise: Vec::new(),
                })?);
            }
            // "Yuna and enchantment creatures you control have ...": the
            // source has them too; "you and other Heroes you control have
            // hexproof": so does its controller.
            if let Ability::Static {
                filter,
                mods,
                condition,
                ..
            } = a
                && (filter.and_you || filter.and_this)
            {
                if filter.and_this {
                    b = b.ability(self.ability(&Ability::Static {
                        filter: Filter::this(),
                        mods: mods.clone(),
                        condition: condition.clone(),
                        cond_first: false,
                        cond_if: false,
                        instead: false,
                        otherwise: Vec::new(),
                    })?);
                }
                if filter.and_you {
                    for m in mods {
                        let kind = match m {
                            Mod::AddKeywords(ks) if ks.as_slice() == [Keyword::Hexproof] => {
                                antikythera_core::card::PlayerStaticKind::Hexproof
                            }
                            Mod::AddKeywords(ks) if ks.as_slice() == [Keyword::Shroud] => {
                                antikythera_core::card::PlayerStaticKind::Shroud
                            }
                            _ => return self.err("`you and ...`: only hexproof or shroud"),
                        };
                        b = b.ability(self.ability(&Ability::PlayerStatic {
                            kind,
                            cond: condition.clone(),
                        })?);
                    }
                }
            }
            // "Equip—Pay {3} or discard a card.": the second equip ability.
            if let Ability::EquipOr { other, targets, .. } = a {
                b = b.ability(self.ability(&equip_ability((**other).clone(), targets))?);
            }
            // "Sacrifice an artifact or discard a nonland card:": the
            // second activated ability.
            if let Ability::ActivatedOr {
                cost,
                other,
                targets,
                effects,
            } = a
            {
                let Some(second) = crate::ast::or_cost_second(cost, other) else {
                    return self
                        .err("an `or` cost needs a last part of a sacrifice, discard, or life");
                };
                b = b.ability(self.ability(&Ability::Activated {
                    cost: second,
                    targets: targets.clone(),
                    effects: effects.clone(),
                    equip: false,
                    cycling: false,
                })?);
            }
            // CR 702.98a: unleash's second static ability, "This permanent
            // can't block as long as it has a +1/+1 counter on it."
            if let Ability::Mechanic(Mechanic::Unleash) = a {
                b = b.ability(unleash_static());
            }
            // CR 702.176a: impending's "As long as this permanent's
            // impending cost was paid and it has a time counter on it, it's
            // not a creature": its other card types replace its own.
            if let Ability::Mechanic(Mechanic::Impending(..)) = a {
                b = b.ability(AbilityDef::Static(StaticAbility {
                    affected: ObjFilter::this(),
                    parts: vec![Modification::SetTypes(antikythera_core::card::TypeSet::of(
                        card.types
                            .iter()
                            .copied()
                            .filter(|t| *t != antikythera_core::card::CardType::Creature),
                    ))],
                    condition: Some(StaticCondition::Impending),
                }));
            }
            // CR 702.95a: soulbond's second trigger, "Whenever another
            // creature you control enters, ... you may pair that creature
            // with this creature".
            if let Ability::Mechanic(Mechanic::Soulbond) = a {
                let second = soulbond_trigger(true);
                b = b.ability(self.ability(&second)?);
            }
            // Modular—Sunburst (CR 702.43b): modular's dies trigger beside
            // the sunburst counters.
            if let Ability::Mechanic(Mechanic::ModularSunburst) = a {
                let second = expand_mechanic(&Mechanic::Modular(0));
                b = b.ability(self.ability(&second)?);
            }
            // "As this creature enters or is turned face up, put ...
            // counters on it": also an enters-with replacement (CR
            // 614.1c).
            if let Ability::AsTurnedFaceUp {
                enters: true,
                kind,
                n,
            } = a
            {
                b = b.ability(AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithCounters {
                        kind: *kind,
                        n: *n,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                }));
            }
            // "... and with first strike": abilities the permanent has as
            // long as it was kicked (fixed as it enters, CR 702.33c).
            // "two +1/+1 counters and a lifelink counter": a second
            // replacement for the second kind.
            if let Ability::EntersWithIf {
                cond,
                more: Some((n, kind)),
                ..
            } = a
            {
                let c = self.static_cond(cond);
                let cond = self.pool.intern_condition(c);
                b = b.ability(AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithCountersIf {
                        cond,
                        kind: *kind,
                        n: *n,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                }));
            }
            // "... and a trample counter": a second replacement.
            if let Ability::Mechanic(Mechanic::KickedWith(_, Some((n, kind)), _)) = a {
                let cond = self.pool.intern_condition(StaticCondition::Kicked);
                b = b.ability(AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithCountersIf {
                        cond,
                        kind: *kind,
                        n: *n,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                }));
            }
            if let Ability::Mechanic(Mechanic::KickedWith(_, _, ks)) = a
                && !ks.is_empty()
            {
                b = b.ability(AbilityDef::Static(StaticAbility {
                    affected: antikythera_core::card::ObjFilter::this(),
                    parts: vec![Modification::AddKeywords(KeywordSet::of(
                        ks.iter().copied(),
                    ))],
                    condition: Some(StaticCondition::Kicked),
                }));
            }
        }
        if let Some(x) = &card.except {
            let mut abilities = Vec::new();
            for a in &x.abilities {
                abilities.push(self.ability(a)?);
            }
            b = b.copy_except(CopyExcept {
                subtypes: x.subtypes.clone(),
                keywords: KeywordSet::of(x.keywords.iter().copied()),
                abilities,
                not_legendary: x.not_legendary,
                types: antikythera_core::card::TypeSet::of(x.types.iter().copied()),
                pt: x.pt,
                colors: x
                    .colors
                    .iter()
                    .fold(antikythera_core::mana::ColorSet::default(), |s, c| {
                        s.with(*c)
                    }),
                legendary: x.legendary,
                exactly: x.exactly,
                own_name: x.own_name,
                no_mana_cost: false,
                colors_exactly: false,
            });
        }
        if haunted.is_some() || haunt_spell.is_some() {
            b = b.haunt(haunted, haunt_spell);
        }
        if let Some(c) = self.cast_snapshot.take() {
            b = b.cast_snapshot(self.pool.intern_condition(c));
        }
        let mut def = b.build();
        for (i, c) in std::mem::take(&mut self.delayed_counts) {
            if i < def.counts.len() {
                def.counts[i] = c;
            } else {
                def.counts.push(c);
            }
        }
        Ok(def)
    }

    /// "A, B, and C" naming no single card: the names, one of them a
    /// card's (a name not in the corpus matches nothing, as alone).
    fn name_list(&self, n: &str) -> Option<Vec<String>> {
        if self.lookup.get(n).is_some() || !n.contains(", and ") {
            return None;
        }
        let names: Vec<String> = n
            .split(", ")
            .map(|p| p.strip_prefix("and ").unwrap_or(p).to_string())
            .collect();
        (names.len() > 2 && names.iter().any(|x| self.lookup.get(x.as_str()).is_some()))
            .then_some(names)
    }

    fn subtypes(&mut self, names: &[String]) -> SubtypeSet {
        names
            .iter()
            .map(|s| {
                if s == crate::ast::EVERY_CREATURE_TYPE {
                    antikythera_core::card::Subtype::ALL_CREATURE_TYPES
                } else {
                    self.pool.subtype(s)
                }
            })
            .collect()
    }

    /// What restricted mana may be spent on (CR 106.6).
    fn mana_restriction(
        &mut self,
        r: &crate::ast::ManaRestriction,
    ) -> antikythera_core::card::ManaRestriction {
        antikythera_core::card::ManaRestriction {
            spells: r.spells.as_ref().map(|f| self.filter(f)),
            abilities: r.abilities,
            ability_source: r.ability_source.as_ref().map(|f| self.filter(f)),
            foretell: r.foretell,
            disturb: r.disturb,
            wording: r.wording,
            plural: r.plural,
            bare: r.bare,
            ways: r.ways,
            x_spells: r.x_spells.as_ref().map(|f| self.filter(f)),
        }
    }

    /// "with power less than or equal to the number of +1/+1 counters
    /// removed this way": the ability's X, known once announced (CR
    /// 602.2b) and so as targets are chosen, like `with power X or less`.
    fn bound_x(
        &self,
        mut s: antikythera_core::card::StatusQuals,
    ) -> antikythera_core::card::StatusQuals {
        if let Some(b) = &mut s.bound
            && let antikythera_core::card::Num::Count(i) = b.n
            && matches!(
                self.card.counts.get(usize::from(i)).map(|c| &c.expr),
                Some(crate::ast::CountExpr::RemovedThisWay(_))
            )
        {
            b.n = antikythera_core::card::Num::X;
        }
        s
    }

    #[allow(clippy::too_many_lines)] // one line per filter field
    fn filter(&mut self, f: &Filter) -> ObjFilter {
        // `named "Sword of Kaldra, Shield of Kaldra, and Helm of Kaldra"`
        // (Shield of Kaldra): any of the names, as alternatives.
        if f.or.is_none()
            && let Some(names) = f.named_card.as_deref().and_then(|n| self.name_list(n))
        {
            let mut out: Option<ObjFilter> = None;
            for n in names.iter().rev() {
                let mut g = f.clone();
                g.named_card = Some(n.clone());
                let mut c = self.filter(&g);
                c.or = out.map(Box::new);
                out = Some(c);
            }
            return out.expect("several names");
        }
        // "that you've put one or more +1/+1 counters on this turn": the
        // game keeps who put counters on what.
        if f.status.counters_put {
            self.pool
                .note_history(antikythera_core::card::CardPool::HISTORY_COUNTERS);
        }
        // "a land card with a basic land type" (CR 205.3i): one of the
        // five.
        if f.basic_land_type {
            let mut g = f.clone();
            g.basic_land_type = false;
            let mut out: Option<ObjFilter> = None;
            for t in ["Forest", "Mountain", "Swamp", "Island", "Plains"] {
                let mut h = g.clone();
                h.subtypes.push(t.to_string());
                let mut one = self.filter(&h);
                one.or = out.map(Box::new);
                out = Some(one);
            }
            return out.expect("five types");
        }

        // "an outlaw" (CR 700.12): one alternative per creature type.
        if let Some(i) = f.subtypes.iter().position(|s| s == crate::ast::OUTLAW) {
            let mut chain = f.or.clone();
            for t in crate::ast::OUTLAW_TYPES.iter().rev() {
                let mut alt = f.clone();
                alt.subtypes[i] = (*t).to_string();
                alt.or = chain;
                chain = Some(Box::new(alt));
            }
            return self.filter(&chain.expect("five alternatives"));
        }
        // "non-outlaw": none of the five creature types.
        if let Some(i) = f.not_subtypes.iter().position(|s| s == crate::ast::OUTLAW) {
            let mut g = f.clone();
            g.not_subtypes.remove(i);
            g.not_subtypes
                .extend(crate::ast::OUTLAW_TYPES.iter().map(|t| (*t).to_string()));
            return self.filter(&g);
        }
        if let Some(h) = historic(f) {
            return self.filter(&h);
        }
        // "that's not historic" (CR 700.6): not an artifact, not
        // legendary, and not a Saga.
        if let Some(i) = f
            .not_subtypes
            .iter()
            .position(|s| s == crate::ast::HISTORIC)
        {
            let mut g = f.clone();
            g.not_subtypes.remove(i);
            g.not_subtypes.push("Saga".to_string());
            g.not_types.push(antikythera_core::card::CardType::Artifact);
            g.not_supertypes
                .push(antikythera_core::card::Supertype::Legendary);
            return self.filter(&g);
        }
        ObjFilter {
            who: f.who,
            types: TypeSet::of(f.types.iter().copied()),
            not_types: TypeSet::of(f.not_types.iter().copied()),
            supertypes: SupertypeSet::of(f.supertypes.iter().copied()),
            not_supertypes: SupertypeSet::of(f.not_supertypes.iter().copied()),
            colors: f.colors.as_ref().map(|c| ColorSet::of(c.iter().copied())),
            not_colors: ColorSet::of(f.not_colors.iter().copied()),
            keywords: KeywordSet::of(f.keywords.iter().copied()),
            not_keywords: KeywordSet::of(f.not_keywords.iter().copied()),
            subtypes: self.subtypes(&f.subtypes),
            not_subtypes: self.subtypes(&f.not_subtypes),
            // "and all other creatures with the same name as that
            // creature": other than the target (`TargetAndGroup`), not the
            // source. "for each player, choose up to one other target
            // artifact or creature that player controls" (Kitesail
            // Larcenist; `DifferentControllers`): other than the source.
            relation: match f.same {
                Some(
                    SameRef::SameNameAs(_)
                    | SameRef::SharesColorWith(_)
                    | SameRef::ExiledName(_)
                    | SameRef::TriggeringName
                    | SameRef::TriggeringTotalPt
                    | SameRef::ExiledType(_)
                    | SameRef::ExiledColor(_)
                    | SameRef::ShareCardType
                    | SameRef::SharePermanentType
                    | SameRef::ShareCreatureType
                    | SameRef::SameController
                    | SameRef::SameOpponent,
                ) => Relation::Any,
                _ => f.relation,
            },
            same: f.same.map(|r| {
                let tmap = self.tmap;
                let target = |n: usize| {
                    SameOf::Target(u8::try_from(target_index(tmap, n)).unwrap_or(u8::MAX))
                };
                match r {
                    SameRef::NamedThis => Same {
                        of: SameOf::Source,
                        what: SameWhat::Name,
                    },
                    SameRef::NotNamedThis => Same {
                        of: SameOf::Source,
                        what: SameWhat::NotName,
                    },
                    SameRef::SameNameAs(n) => Same {
                        of: target(n),
                        what: SameWhat::Name,
                    },
                    SameRef::ShareCardType => Same {
                        of: target(0),
                        what: SameWhat::SharesType,
                    },
                    SameRef::SharePermanentType => Same {
                        of: target(0),
                        what: SameWhat::SharesPermanentType,
                    },
                    SameRef::ShareCreatureType => Same {
                        of: target(0),
                        what: SameWhat::SharesCreatureType,
                    },
                    SameRef::DifferentControllers => Same {
                        of: target(0),
                        what: SameWhat::DifferentController,
                    },
                    SameRef::SameController
                    | SameRef::SameOpponent
                    | SameRef::WithSameController => Same {
                        of: target(0),
                        what: SameWhat::SameController,
                    },
                    SameRef::SharesColorWith(n) => Same {
                        of: target(n),
                        what: SameWhat::Color,
                    },
                    SameRef::ItsColors => Same {
                        of: SameOf::Source,
                        what: SameWhat::Color,
                    },
                    SameRef::LesserPower => Same {
                        of: SameOf::Source,
                        what: SameWhat::LesserPower,
                    },
                    SameRef::GreaterPower => Same {
                        of: SameOf::Source,
                        what: SameWhat::GreaterPower,
                    },
                    SameRef::ManaValueAtMostPower => Same {
                        of: SameOf::Source,
                        what: SameWhat::ManaValueAtMostPower,
                    },
                    SameRef::LesserManaValue | SameRef::LesserManaValueThanDied => Same {
                        of: SameOf::Triggering,
                        what: SameWhat::LesserManaValue,
                    },
                    SameRef::NotTriggering => Same {
                        of: SameOf::Triggering,
                        what: SameWhat::NotIt,
                    },
                    SameRef::TriggeringName => Same {
                        of: SameOf::Triggering,
                        what: SameWhat::Name,
                    },
                    SameRef::TriggeringTotalPt => Same {
                        of: SameOf::Triggering,
                        what: SameWhat::TotalPowerToughness,
                    },
                    SameRef::ExiledName(a) => Same {
                        of: SameOf::Exiled(a),
                        what: SameWhat::Name,
                    },
                    SameRef::ExiledType(a) => Same {
                        of: SameOf::Exiled(a),
                        what: SameWhat::SharesType,
                    },
                    SameRef::ExiledColor(a) => Same {
                        of: SameOf::Exiled(a),
                        what: SameWhat::Color,
                    },
                }
            }),
            // `named "Keimi"`: a token definition's name; an unknown one
            // matches nothing.
            // A card compiled later (the three Workers name each other)
            // gets its slot now.
            named: f.named_card.as_ref().map(|n| {
                let known = self.pool.lookup(n).or_else(|| {
                    let later = self.lookup.get(n).is_some_and(|c| {
                        c.kind == Kind::Card && c.name == *n && c.faces.is_empty()
                    });
                    if later { self.pool.reserve(n) } else { None }
                });
                (
                    known.unwrap_or(antikythera_core::card::CardRef(u32::MAX)),
                    true,
                )
            }),
            enchanted: f.enchanted,
            chosen_linked: f.chosen_linked,
            paired: f.paired.is_some(),
            no_abilities: f.no_abilities,
            any_types: TypeSet::of(f.any_types.iter().copied()),
            power: f.power,
            toughness: f.toughness,
            mana_value: f.mana_value,
            color_count: f.color_count,
            tapped: f.tapped,
            attacking: f.attacking,
            blocking: f.blocking,
            damaged: f.damaged,
            status: {
                let mut q = self.bound_x(f.status);
                q.attached_sub = f.attached_sub.as_deref().map(|s| self.pool.subtype(s));
                q
            },
            // "equal to the chosen number" is filled in with the choice.
            chosen: f.chosen.is_some() || f.status.equal_chosen.is_some(),
            attached_to: f.attached_to.map(|a| {
                use crate::ast::AttachedRef;
                use antikythera_core::card::AttachedTo;
                match a {
                    AttachedRef::Source => AttachedTo::Source,
                    AttachedRef::Host => AttachedTo::SourceHost,
                    AttachedRef::TriggeringObject => AttachedTo::TriggeringObject,
                    AttachedRef::You => AttachedTo::Controller,
                    AttachedRef::Target(n) | AttachedRef::ThatTarget(n) => AttachedTo::Target(
                        u8::try_from(target_index(self.tmap, n)).unwrap_or(u8::MAX),
                    ),
                }
            }),
            combat_with: f.combat_with.map(|r| {
                use crate::ast::CombatRef;
                use antikythera_core::card::CombatWith;
                match r {
                    CombatRef::BlockingThis
                    | CombatRef::BlockingIt
                    | CombatRef::ThatsBlockingIt => CombatWith::Blocking,
                    CombatRef::BlockedByThis | CombatRef::BlockedByIt => CombatWith::BlockedBy,
                    CombatRef::BlockingOrBlockedByThis | CombatRef::BlockingOrBlockedByIt => {
                        CombatWith::BlockingOrBlockedBy
                    }
                    CombatRef::CrewedIt => CombatWith::Crewed,
                    CombatRef::SaddledIt => CombatWith::Saddled,
                    CombatRef::CrewedByThis => CombatWith::CrewedBy,
                }
            }),
            // "for each creature target opponent controls" after "If this
            // spell was kicked, instead" (Mirror Universe Intrusion): the
            // player target's index in the engine's list.
            that_player: f.that_player.map(|t| {
                use antikythera_core::card::ThatPlayer as T;
                let ix = |n: u8| {
                    u8::try_from(target_index(self.tmap, usize::from(n))).unwrap_or(u8::MAX)
                };
                match t {
                    T::Target(n) => T::Target(ix(n)),
                    T::ControllerOf(n) => T::ControllerOf(ix(n)),
                    T::TargetOrController { n, planeswalker } => T::TargetOrController {
                        n: ix(n),
                        planeswalker,
                    },
                    t => t,
                }
            }),
            not_attached: f.not_attached,
            not_granter: f.not_granter,
            enchanted_player: f.enchanted_player,
            controlled_by: None,
            name_unlike: f.name_unlike.as_ref().map(|g| Box::new(self.filter(g))),
            // "an instant or sorcery card with the same name as a card in
            // your graveyard", "a creature or planeswalker spell with the
            // same name as ...": the name qualifier is both sides'.
            name_like: f
                .name_like
                .as_ref()
                .or_else(|| f.or.as_ref().and_then(|a| a.name_like.as_ref()))
                .map(|g| Box::new(self.filter(g))),
            or: f.or.as_ref().map(|a| {
                let mut c = self.filter(a);
                if c.name_like.is_none()
                    && let Some(g) = &f.name_like
                {
                    c.name_like = Some(Box::new(self.filter(g)));
                }
                Box::new(c)
            }),
            targeting: f.targeting.as_ref().map(|t| {
                Box::new(antikythera_core::card::SpellTargets {
                    you: t.you,
                    player: t.player,
                    filter: t.filter.as_ref().map(|g| self.filter(g)),
                    opponent: t.opponent,
                    single: t.single,
                })
            }),
        }
    }

    /// A mode list; with `both`, a third mode that is the two together
    /// ("choose one or both", CR 700.2); with `two`, only the pairs of
    /// different modes ("choose two", CR 700.2d), each made like "both".
    fn modes(
        &mut self,
        modes: &[crate::ast::Mode],
        both: bool,
        two: bool,
    ) -> Result<Vec<CoreMode>, CompileError> {
        let mut out = Vec::new();
        for m in modes {
            out.push(CoreMode {
                targets: {
                    let ts = self.targets(&m.targets, &m.effects);
                    self.tmap.they_target = chooses_player_first(&m.targets, &m.effects);
                    ts
                },
                effects: self.sentences(&m.effects)?,
                text: render::mode_text(self.card, m, self.lookup)
                    .trim_end_matches('.')
                    .to_string(),
                split: None,
                split2: None,
                more: Vec::new(),
                once: antikythera_core::card::ModeOnce::Any,
                name: m.name.clone(),
                up_to: None,
                when: None,
            });
        }
        let pair = |a: &CoreMode, b: &CoreMode| {
            // The first mode ends with a variable target group (CR
            // 601.2c), which the engine takes to the end of the targets:
            // the second mode's targets go first. Its effects still happen
            // second, each part seeing its own targets.
            if matches!(a.targets.last(), Some(TargetSpec::Many(_))) && !b.targets.is_empty() {
                return CoreMode {
                    targets: b.targets.iter().chain(&a.targets).copied().collect(),
                    effects: a.effects.iter().chain(&b.effects).cloned().collect(),
                    text: format!("{} + {}", a.text, b.text),
                    split: Some((0, u16::try_from(b.targets.len()).unwrap_or(u16::MAX))),
                    split2: Some((u16::try_from(a.effects.len()).unwrap_or(u16::MAX), 0)),
                    more: Vec::new(),
                    once: antikythera_core::card::ModeOnce::Any,
                    name: None,
                    up_to: None,
                    when: None,
                };
            }
            CoreMode {
                targets: a.targets.iter().chain(&b.targets).copied().collect(),
                effects: a.effects.iter().chain(&b.effects).cloned().collect(),
                text: format!("{} + {}", a.text, b.text),
                split: Some((
                    u16::try_from(a.effects.len()).unwrap_or(u16::MAX),
                    u16::try_from(a.targets.len()).unwrap_or(u16::MAX),
                )),
                split2: None,
                more: Vec::new(),
                once: antikythera_core::card::ModeOnce::Any,
                name: None,
                up_to: None,
                when: None,
            }
        };
        if two {
            // The chosen mode is kept in three bits (`CastInfo`): at most
            // four modes, six pairs. The pairs alone are the modes; the
            // single modes are read back from them.
            if !(3..=4).contains(&out.len()) || modes.iter().any(|m| m.name.is_some()) {
                return self.err("`choose two` takes three or four unnamed modes");
            }
            let mut pairs = Vec::new();
            for i in 0..out.len() {
                for j in i + 1..out.len() {
                    pairs.push(pair(&out[i], &out[j]));
                }
            }
            return Ok(pairs);
        }
        if both {
            let [a, b] = out.as_slice() else {
                return self.err("`choose one or both` takes two modes");
            };
            let both = pair(a, b);
            out.push(both);
        }
        Ok(out)
    }

    /// An ability the source has only while `c` holds ("Max speed —
    /// ...", "2+ | ..."): a static ability's or cost change's condition,
    /// an activated ability's activation condition, a triggered
    /// ability's condition as it triggers. A triggered ability checks it
    /// again on resolution; neither speed nor charge counters normally
    /// fall in between.
    fn while_holds(
        &mut self,
        mut a: AbilityDef,
        c: StaticCondition,
        what: &str,
    ) -> Result<AbilityDef, CompileError> {
        match &mut a {
            AbilityDef::Static(sa) => {
                sa.condition = Some(match sa.condition.take() {
                    Some(own) => StaticCondition::And(Box::new(own), Box::new(c)),
                    None => c,
                });
            }
            AbilityDef::Activated(aa) => aa.conditions.push(c),
            AbilityDef::Triggered(ta) if ta.condition.is_none() => {
                let i = self.pool.intern_condition(c);
                ta.condition = Some(antikythera_core::card::Condition::Static(i));
            }
            // A trigger with an "if" of its own: both.
            AbilityDef::Triggered(ta)
                if let Some(antikythera_core::card::Condition::Static(j)) = ta.condition =>
            {
                let both =
                    StaticCondition::And(Box::new(c), Box::new(self.pool.condition(j).clone()));
                let i = self.pool.intern_condition(both);
                ta.condition = Some(antikythera_core::card::Condition::Static(i));
            }
            AbilityDef::CostChange(cc) if cc.cond.is_none() => {
                cc.cond = Some(self.pool.intern_condition(c));
            }
            AbilityDef::Replacement(r) if r.condition.is_none() => {
                r.condition = Some(self.pool.intern_condition(c));
            }
            // "• Mardu — If a creature attacking causes a triggered ability
            // ... to trigger, that ability triggers an additional time."
            AbilityDef::TriggerAgain { condition, .. } if condition.is_none() => {
                *condition = Some(self.pool.intern_condition(c));
            }
            // "• Sultai — You may play lands from your graveyard." (a
            // player-level static, judged for its source, CR 611.3a).
            AbilityDef::PlayerStatic { condition, .. } => {
                let both = match condition.take() {
                    Some(j) => {
                        StaticCondition::And(Box::new(c), Box::new(self.pool.condition(j).clone()))
                    }
                    None => c,
                };
                *condition = Some(self.pool.intern_condition(both));
            }
            _ => {
                return self.err(format!(
                    "{what} applies to a static, activated, triggered, or cost ability"
                ));
            }
        }
        Ok(a)
    }

    /// What a gift gives the chosen opponent (CR 702.174d-h); the game
    /// has one opponent, so it is each opponent.
    fn gift_effects(
        &mut self,
        kind: crate::ast::GiftKind,
    ) -> Result<Vec<CoreEffect>, CompileError> {
        use crate::ast::{Effect as E, GiftKind, Recipient as R};
        let token = |name: &str, tapped: bool| E::CreateToken {
            token: name.to_string(),
            count: Num::N(1),
            tapped,
            attacking: false,
            who: Some(R::EachOpponent),
            it_has: false,
            attached: None,
            sized: None,
            blocking: None,
        };
        let e = match kind {
            GiftKind::Card => E::DrawCards {
                count: Num::N(1),
                who: Some(R::EachOpponent),
            },
            GiftKind::Food => token("Food", false),
            GiftKind::TappedFish => token("1/1 blue Fish creature", true),
            GiftKind::Treasure => token("Treasure", false),
        };
        let mut out = self.sentences(&[Sentence::new(vec![e])])?;
        // "Whenever you give a gift" triggers after it is given.
        out.push(CoreEffect::GaveGift);
        Ok(out)
    }

    /// The modes under another head (CR 700.2). "Choose one or more":
    /// every nonempty set of the printed modes, the set with bits `b` at
    /// index `b - 1` (as spree). "Choose up to N": the sets of at most N
    /// modes in the same order, then no mode at all. "Choose one that
    /// hasn't been chosen": the printed modes, each chosen at most once
    /// (`Mode::once`).
    fn head_modes(
        &mut self,
        head: crate::ast::ModeHead,
        modes: &[crate::ast::Mode],
    ) -> Result<Vec<CoreMode>, CompileError> {
        use crate::ast::ModeHead;
        let mut singles = self.modes(modes, false, false)?;
        let n = singles.len();
        let most = match head {
            ModeHead::Unchosen {
                this_turn, lose, ..
            } => {
                let once = if this_turn {
                    antikythera_core::card::ModeOnce::ThisTurn
                } else {
                    antikythera_core::card::ModeOnce::Ever
                };
                for m in &mut singles {
                    m.once = once;
                    // "choose one that hasn't been chosen and you lose 2
                    // life —": every mode with the life loss.
                    if lose > 0 {
                        m.effects.push(CoreEffect::LoseLife {
                            amount: antikythera_core::card::Num::N(u32::from(lose)),
                            who: CoreRecipient::You,
                        });
                    }
                }
                return Ok(singles);
            }
            ModeHead::OneOrMore | ModeHead::AnyNumber | ModeHead::UpToNum(_) => n,
            ModeHead::OneOrBoth if n == 2 => n,
            ModeHead::OneOrBoth => return self.err("`choose one or both` takes two modes"),
            ModeHead::UpTo(k) | ModeHead::ReturnTargets(k) => usize::from(k).min(n),
            ModeHead::Repeat { n: k, up_to } => return self.repeat_modes(&singles, k, up_to),
        };
        // The chosen mode is kept in five bits (`CastInfo`).
        if !(2..=5).contains(&n) {
            return self.err("`choose one or more` and `choose up to` take two to five modes");
        }
        let mut out = Vec::new();
        for bits in 1..(1usize << n) {
            if bits.count_ones() as usize > most {
                continue;
            }
            let parts: Vec<&CoreMode> = (0..n)
                .filter(|i| bits & (1 << i) != 0)
                .map(|i| &singles[i])
                .collect();
            let mut m = combined_mode(&parts);
            if let ModeHead::UpToNum(x) = head {
                m.up_to = Some((x, u8::try_from(parts.len()).unwrap_or(u8::MAX)));
            }
            out.push(m);
        }
        if matches!(
            head,
            ModeHead::UpTo(_)
                | ModeHead::AnyNumber
                | ModeHead::UpToNum(_)
                | ModeHead::ReturnTargets(_)
        ) {
            out.push(combined_mode(&[]));
        }
        if out.len() > 32 {
            return self.err("at most thirty-two sets of modes");
        }
        Ok(out)
    }

    /// "Choose three. You may choose the same mode more than once." (CR
    /// 700.2d): every combination of exactly `k` of the modes (`up_to`: one
    /// to `k`, then no mode at all, last), a mode repeated allowed, each
    /// mode's instances in printed order, in dictionary order of their
    /// modes' numbers (1+1+1, 1+1+2, ..., 3+3+3).
    fn repeat_modes(
        &mut self,
        singles: &[CoreMode],
        k: u8,
        up_to: bool,
    ) -> Result<Vec<CoreMode>, CompileError> {
        fn combos(
            n: usize,
            from: usize,
            left: u8,
            cur: &mut Vec<usize>,
            out: &mut Vec<Vec<usize>>,
        ) {
            for i in from..n {
                cur.push(i);
                out.push(cur.clone());
                if left > 1 {
                    combos(n, i, left - 1, cur, out);
                }
                cur.pop();
            }
        }
        let mut sets = Vec::new();
        combos(singles.len(), 0, k, &mut Vec::new(), &mut sets);
        let mut out: Vec<CoreMode> = sets
            .iter()
            .filter(|s| up_to || s.len() == usize::from(k))
            .map(|s| combined_mode(&s.iter().map(|i| &singles[*i]).collect::<Vec<_>>()))
            .collect();
        if up_to {
            out.push(combined_mode(&[]));
        }
        if out.len() > 32 {
            return self.err("at most thirty-two sets of modes");
        }
        Ok(out)
    }

    /// A spree spell's modes (CR 702.172a): every nonempty set of the
    /// printed modes, the set with bits `b` at index `b - 1`, each made of
    /// its modes' targets and effects in printed order (`split`, `split2`
    /// where the second and third begin).
    fn spree_modes(
        &mut self,
        modes: &[(antikythera_core::mana::ManaCost, crate::ast::Mode)],
    ) -> Result<Vec<CoreMode>, CompileError> {
        let singles: Vec<crate::ast::Mode> = modes.iter().map(|(_, m)| m.clone()).collect();
        let singles = self.modes(&singles, false, false)?;
        let n = singles.len();
        let mut out = Vec::new();
        for bits in 1..(1usize << n) {
            let parts: Vec<&CoreMode> = (0..n)
                .filter(|i| bits & (1 << i) != 0)
                .map(|i| &singles[i])
                .collect();
            let mut m = CoreMode {
                targets: Vec::new(),
                effects: Vec::new(),
                text: String::new(),
                split: None,
                split2: None,
                more: Vec::new(),
                once: antikythera_core::card::ModeOnce::Any,
                name: None,
                up_to: None,
                when: None,
            };
            for (k, p) in parts.iter().enumerate() {
                let at = (
                    u16::try_from(m.effects.len()).unwrap_or(u16::MAX),
                    u16::try_from(m.targets.len()).unwrap_or(u16::MAX),
                );
                match k {
                    0 => {}
                    1 => m.split = Some(at),
                    _ => m.split2 = Some(at),
                }
                m.targets.extend(p.targets.iter().copied());
                m.effects.extend(p.effects.iter().cloned());
            }
            m.text = parts
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join(" + ");
            out.push(m);
        }
        Ok(out)
    }

    /// "Choose up to five {P} worth of modes. You may choose the same mode
    /// more than once." (CR 700.2d, 700.2i): every nonempty combination of
    /// the modes, repeats allowed, whose pawprints total at most `limit`,
    /// each mode's instances in printed order. The combinations are listed
    /// in dictionary order of their modes' numbers (1, 1+1, 1+1+1, ...,
    /// 1+2, ..., 2, ...).
    fn pawprint_modes(
        &mut self,
        limit: u8,
        modes: &[(u8, crate::ast::Mode)],
    ) -> Result<Vec<CoreMode>, CompileError> {
        fn combos(
            weights: &[u8],
            from: usize,
            left: u8,
            cur: &mut Vec<usize>,
            out: &mut Vec<Vec<usize>>,
        ) {
            for i in from..weights.len() {
                if weights[i] > left {
                    continue;
                }
                cur.push(i);
                out.push(cur.clone());
                combos(weights, i, left - weights[i], cur, out);
                cur.pop();
            }
        }
        let singles: Vec<crate::ast::Mode> = modes.iter().map(|(_, m)| m.clone()).collect();
        let singles = self.modes(&singles, false, false)?;
        let weights: Vec<u8> = modes.iter().map(|(w, _)| *w).collect();
        let mut sets = Vec::new();
        combos(&weights, 0, limit, &mut Vec::new(), &mut sets);
        let mut out = Vec::new();
        for set in sets {
            let mut m = CoreMode {
                targets: Vec::new(),
                effects: Vec::new(),
                text: String::new(),
                split: None,
                split2: None,
                more: Vec::new(),
                once: antikythera_core::card::ModeOnce::Any,
                name: None,
                up_to: None,
                when: None,
            };
            for (k, i) in set.iter().enumerate() {
                let p = &singles[*i];
                let at = (
                    u16::try_from(m.effects.len()).unwrap_or(u16::MAX),
                    u16::try_from(m.targets.len()).unwrap_or(u16::MAX),
                );
                match k {
                    0 => {}
                    1 => m.split = Some(at),
                    2 => m.split2 = Some(at),
                    _ => m.more.push(at),
                }
                m.targets.extend(p.targets.iter().copied());
                m.effects.extend(p.effects.iter().cloned());
            }
            m.text = set
                .iter()
                .map(|i| singles[*i].text.as_str())
                .collect::<Vec<_>>()
                .join(" + ");
            out.push(m);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_lines)] // one arm per condition
    fn static_cond(&mut self, c: &StaticCond) -> StaticCondition {
        match c {
            StaticCond::CardsInExile(n) => StaticCondition::CardsInExile(*n),
            StaticCond::CardsInGraveyard(n) | StaticCond::YouHaveCardsInGraveyard(n) => {
                StaticCondition::CardsInGraveyard(*n)
            }
            StaticCond::TopCard(f) => StaticCondition::TopCard(self.filter(f)),
            StaticCond::CountBelow(c, n) => StaticCondition::Not(Box::new(
                StaticCondition::CountAtLeast(Box::new(self.count_expr(c)), *n),
            )),
            // `x where <count> 6 or more`: the earlier sentence's X,
            // counted again.
            StaticCond::XWhereAtLeastLibrary(c) => {
                StaticCondition::CountAtLeastLibrary(Box::new(self.count_expr(c)))
            }
            StaticCond::CountAtLeast(c, n) | StaticCond::XWhereAtLeast(c, n) => {
                StaticCondition::CountAtLeast(Box::new(self.count_expr(c)), *n)
            }
            StaticCond::CardTypesInGraveyard(n) => StaticCondition::CardTypesInGraveyard(*n),
            StaticCond::YouControl { filter, at_least }
            | StaticCond::YouControlAtLeast {
                filter,
                n: at_least,
            } => StaticCondition::YouControl {
                filter: self.filter(filter).who(Who::You),
                at_least: *at_least,
            },
            StaticCond::TeamControls(filter) | StaticCond::YouControlOneOrMore(filter) => {
                StaticCondition::YouControl {
                    filter: self.filter(filter).who(Who::You),
                    at_least: 1,
                }
            }
            StaticCond::YourTurn | StaticCond::DuringYourTurn => StaticCondition::YourTurn,
            StaticCond::NotYourTurn => StaticCondition::NotYourTurn,
            StaticCond::NotTheirTurn => StaticCondition::NotTheirTurn,
            StaticCond::TheyLostLife => StaticCondition::ThatLostLife,
            StaticCond::WonClash => StaticCondition::WonClash,
            StaticCond::ItAttachedTo(filter) => {
                StaticCondition::TriggerAttachedTo(self.filter(filter))
            }
            StaticCond::YouControlGreaterMv { filter, target } => {
                StaticCondition::YouControlGreaterMv {
                    filter: self.filter(filter).who(Who::You),
                    target: u8::try_from(*target).unwrap_or(u8::MAX),
                }
            }
            // No opponent has more life: the most or tied for most.
            StaticCond::MostLife => StaticCondition::Not(Box::new(
                StaticCondition::OpponentHasMore(antikythera_core::card::MoreWhat::Life),
            )),
            // The resolving spell's first targeted player.
            StaticCond::TargetMoreHand { .. } => {
                StaticCondition::PlayerMoreHand(antikythera_core::card::HandPlayer::That)
            }
            StaticCond::TargetLife { life, cmp, .. } => StaticCondition::ThatLife {
                n: *life,
                cmp: *cmp,
            },
            StaticCond::AttackerIs { filter, you } => StaticCondition::Attacking {
                filter: self.filter(filter),
                you: *you,
            },
            StaticCond::CastDuringMain
            | StaticCond::ControlledAsCast(_)
            | StaticCond::CastAsNth(_) => {
                let inner = match c {
                    StaticCond::ControlledAsCast(f) => StaticCondition::YouControl {
                        filter: self.filter(f).who(Who::You),
                        at_least: 1,
                    },
                    // The Nth: exactly N - 1 cast before it, judged as the
                    // cast begins (CR 601.2a; the spell is counted as cast
                    // only once it becomes cast, CR 601.2i).
                    StaticCond::CastAsNth(n) => StaticCondition::Happened {
                        count: TurnCount::of(TurnEvent::Cast, TurnWho::You),
                        cmp: antikythera_core::card::Cmp::Exactly,
                        n: n.saturating_sub(1),
                    },
                    _ => StaticCondition::During(antikythera_core::card::TurnTime::YourMain),
                };
                self.cast_snapshot = Some(inner.clone());
                StaticCondition::AsCast(Box::new(inner))
            }
            StaticCond::Attacking => StaticCondition::SourceAttacking,
            StaticCond::Enchanted => StaticCondition::SourceEnchanted,
            StaticCond::Equipped => StaticCondition::SourceEquipped,
            StaticCond::Monstrous => StaticCondition::SourceMonstrous,
            StaticCond::Renowned => StaticCondition::SourceRenowned,
            StaticCond::Suspected(b) => StaticCondition::SourceSuspected(*b),
            StaticCond::OpponentLifeAtMost(n) => StaticCondition::OpponentLifeAtMost(*n),
            StaticCond::UnspentMana(n) => StaticCondition::UnspentMana(*n),
            StaticCond::MoreLifeThanOpponent => StaticCondition::MoreLifeThanOpponent,
            StaticCond::BasicLandTypes(n) => StaticCondition::BasicLandTypes(*n),
            StaticCond::LifeVsStarting {
                at_least, below, ..
            } => StaticCondition::LifeVsStarting {
                at_least: *at_least,
                below: *below,
            },
            StaticCond::YourLifeBelow(n) => StaticCondition::YourLife {
                n: n.saturating_sub(1),
                at_least: false,
            },
            StaticCond::YourLife { n, at_least, .. } => StaticCondition::YourLife {
                n: *n,
                at_least: *at_least,
            },
            StaticCond::AnyPlayerLifeAtMost(n) => StaticCondition::AnyPlayerLifeAtMost(*n),
            StaticCond::YourLifeExactly(n) => StaticCondition::YourLifeExactly(*n),
            StaticCond::LifeAtMostHalfStarting => StaticCondition::LifeAtMostHalfStarting,
            StaticCond::OpponentPoisonAtLeast(n) => StaticCondition::OpponentPoisonAtLeast(*n),
            StaticCond::SourceCounters { kind, n, at_least }
            | StaticCond::SourceCountersNamed { kind, n, at_least } => {
                StaticCondition::SourceCounters {
                    kind: *kind,
                    n: *n,
                    at_least: *at_least,
                }
            }
            StaticCond::SourceCountersFewerThan { kind, n } => StaticCondition::SourceCounters {
                kind: *kind,
                n: n - 1,
                at_least: false,
            },
            StaticCond::SourceCountersOneOrMore(kind) => StaticCondition::SourceCounters {
                kind: *kind,
                n: 1,
                at_least: true,
            },
            StaticCond::SourceCounterParity(even) => {
                StaticCondition::SourceCounterParity { even: *even }
            }
            StaticCond::SourceHasNoCounters(kind) | StaticCond::SourceLacksCounter(kind) => {
                StaticCondition::SourceCounters {
                    kind: *kind,
                    n: 0,
                    at_least: false,
                }
            }
            // "fewer than three": two or fewer; "exactly four": four or
            // more and four or fewer.
            StaticCond::SourceCountersBound {
                kind,
                n,
                exact: false,
            } => StaticCondition::SourceCounters {
                kind: *kind,
                n: n.saturating_sub(1),
                at_least: false,
            },
            StaticCond::SourceCountersBound {
                kind,
                n,
                exact: true,
            } => StaticCondition::And(
                Box::new(StaticCondition::SourceCounters {
                    kind: *kind,
                    n: *n,
                    at_least: true,
                }),
                Box::new(StaticCondition::SourceCounters {
                    kind: *kind,
                    n: *n,
                    at_least: false,
                }),
            ),
            StaticCond::SourceCountersThere { kind, n, .. } => StaticCondition::SourceCounters {
                kind: *kind,
                n: *n,
                at_least: true,
            },
            StaticCond::DefenderControls { filter, at_least } => {
                StaticCondition::DefenderControls {
                    filter: self.filter(filter).who(Who::You),
                    at_least: *at_least,
                }
            }
            StaticCond::OnBattlefield { filter, at_least } => StaticCondition::OnBattlefield {
                filter: self.filter(filter),
                at_least: *at_least,
            },
            StaticCond::DefenderPoisoned => StaticCondition::DefenderPoisoned,
            StaticCond::OthersInCombat {
                filter,
                at_least,
                also,
                block,
            } => StaticCondition::OthersInCombat {
                filter: self.filter(filter),
                at_least: *at_least,
                also: *also,
                block: *block,
            },
            StaticCond::MoreCreaturesThanOpponent { attacking } => {
                StaticCondition::MoreCreaturesThanOpponent {
                    attacking: *attacking,
                }
            }
            StaticCond::PlayerControlsNone(filter) => {
                StaticCondition::PlayerControlsNone(self.filter(filter))
            }
            StaticCond::YouControlNone(filter) | StaticCond::YouDontControl(filter) => {
                StaticCondition::YouControlNone(self.filter(filter).who(Who::You))
            }
            StaticCond::OpponentsControlNone(filter) => {
                StaticCondition::YouControlNone(self.filter(filter).who(Who::Opponents))
            }
            StaticCond::YouControlAtMost { filter, n } => StaticCondition::YouControlAtMost {
                filter: self.filter(filter).who(Who::You),
                n: *n,
            },
            StaticCond::YouControlExactly { filter, n } => StaticCondition::And(
                Box::new(StaticCondition::YouControl {
                    filter: self.filter(filter).who(Who::You),
                    at_least: *n,
                }),
                Box::new(StaticCondition::YouControlAtMost {
                    filter: self.filter(filter).who(Who::You),
                    n: *n,
                }),
            ),
            StaticCond::PlayerDiscardedThisTurn => StaticCondition::Or(
                Box::new(StaticCondition::happened(
                    TurnEvent::Discarded,
                    TurnWho::You,
                )),
                Box::new(StaticCondition::happened(
                    TurnEvent::Discarded,
                    TurnWho::Opponent,
                )),
            ),
            StaticCond::YouControlEach(filters) => StaticCondition::YouControlEach(
                filters
                    .iter()
                    .map(|f| self.filter(f).who(Who::You))
                    .collect(),
            ),
            StaticCond::AttackedThisTurn => {
                StaticCondition::happened(TurnEvent::Attacked, TurnWho::You)
            }
            StaticCond::UnlockedDoors(n) => StaticCondition::UnlockedDoors(*n),
            StaticCond::UnlockedDoorNames(n) => StaticCondition::UnlockedDoorNames(*n),
            StaticCond::AttackedWith(f) => listed(TurnEvent::Attacked, self.filter(f), 1, false),
            StaticCond::AttackedThisCombat(fs) => fs
                .iter()
                .map(|f| listed(TurnEvent::CombatAttacked, self.filter(f), 1, false))
                .reduce(|a, b| StaticCondition::And(Box::new(a), Box::new(b)))
                .expect("a filter"),
            // `had` is wording.
            StaticCond::EnteredWith { filter, .. } => {
                listed(TurnEvent::Entered, self.filter(filter), 1, false)
            }
            StaticCond::EnteredAtLeast { filter, n, .. } => {
                listed(TurnEvent::Entered, self.filter(filter), *n, false)
            }
            StaticCond::AttackedBattleThisTurn => StaticCondition::SourceAttackedBattle,
            StaticCond::AttackedLastTurn => StaticCondition::AttackedLastTurn,
            StaticCond::CreatureDiedThisTurn => {
                StaticCondition::happened(TurnEvent::Died, TurnWho::Anyone)
            }
            StaticCond::OpponentDamagedThisTurn => {
                StaticCondition::happened(TurnEvent::Damaged, TurnWho::Opponent)
            }
            StaticCond::OpponentLostLifeThisTurn => {
                StaticCondition::happened(TurnEvent::LifeLost, TurnWho::Opponent)
            }
            StaticCond::OpponentCastThisTurn => {
                StaticCondition::happened(TurnEvent::Cast, TurnWho::Opponent)
            }
            // Any one opponent's events (`GameState::turn_count_holds`).
            StaticCond::OpponentDid { what, filter, n } => {
                use crate::ast::OppDid;
                let kind = match what {
                    OppDid::HadEnter => TurnEvent::Entered,
                    OppDid::Cast => TurnEvent::Cast,
                    OppDid::GainedLife => TurnEvent::LifeGained,
                    OppDid::Drew => TurnEvent::Drew,
                    OppDid::CardsToGraveyard => TurnEvent::CardToGraveyard,
                    OppDid::Searched => TurnEvent::Searched,
                };
                StaticCondition::Happened {
                    count: TurnCount {
                        filter: filter.as_ref().map(|f| Box::new(self.filter(f))),
                        ..TurnCount::of(kind, TurnWho::Opponent)
                    },
                    cmp: antikythera_core::card::Cmp::AtLeast,
                    n: *n,
                }
            }
            StaticCond::PermanentLeftThisTurn { .. } => {
                StaticCondition::happened(TurnEvent::PermanentLeft, TurnWho::You)
            }
            StaticCond::Escaped => StaticCondition::Escaped,
            StaticCond::Kicked => StaticCondition::Kicked,
            StaticCond::Bargained => StaticCondition::Bargained,
            StaticCond::Teamwork => StaticCondition::Teamwork,
            StaticCond::Beheld => StaticCondition::Beheld,
            StaticCond::NoManaSpent | StaticCond::NoneCastWithMana => StaticCondition::NoManaSpent,
            StaticCond::XIs { n, at_least } => StaticCondition::XIs {
                n: *n,
                at_least: *at_least,
            },
            StaticCond::XIsGreater(n) => StaticCondition::XIs {
                n: *n,
                at_least: true,
            },
            StaticCond::NotKicked => StaticCondition::NotKicked,
            StaticCond::ThatKicked => StaticCondition::ThatKicked,
            StaticCond::Impending => StaticCondition::Impending,
            StaticCond::SneakPaid(p) => StaticCondition::SneakPaid(*p),
            StaticCond::SneakPaidThisTurn(p) => StaticCondition::SneakPaidThisTurn(*p),
            StaticCond::MayhemPaid => StaticCondition::MayhemPaid,
            StaticCond::ProwlPaid => StaticCondition::ProwlPaid,
            StaticCond::KickedWith(i) => StaticCondition::KickedWith(*i),
            StaticCond::SpentBoth(a, b) => {
                let spent = |c| StaticCondition::ManaSpent {
                    kind: antikythera_core::card::SpentKind::Color(c),
                    at_least: 1,
                    that: false,
                };
                StaticCondition::And(Box::new(spent(*a)), Box::new(spent(*b)))
            }
            StaticCond::ThatNoneSpent { colored, that } => StaticCondition::ThatNoneSpent {
                colored: *colored,
                that: *that,
            },
            StaticCond::AltPaid { kind, this } => StaticCondition::AltPaid {
                kind: *kind,
                this: *this,
            },
            StaticCond::MoreVotes { index, ties, .. } => StaticCondition::MoreVotes {
                index: *index,
                ties: *ties,
            },
            StaticCond::WebSlung(p) => StaticCondition::WebSlung(*p),
            StaticCond::EvidenceCollected | StaticCond::AdditionalCostPaid => {
                StaticCondition::OptionalCostPaid
            }
            StaticCond::Saddled => StaticCondition::Saddled,
            StaticCond::NotSaddled => StaticCondition::Not(Box::new(StaticCondition::Saddled)),
            StaticCond::LandEnteredThisTurn => {
                StaticCondition::happened(TurnEvent::LandEntered, TurnWho::You)
            }
            StaticCond::ArtifactEnteredThisTurn | StaticCond::ThisOrArtifactEnteredThisTurn => {
                StaticCondition::happened(TurnEvent::ArtifactEntered, TurnWho::You)
            }
            StaticCond::CardsDrawnThisTurn(n) | StaticCond::DrawnThisTurn(n) => {
                at_least(TurnEvent::Drew, TurnWho::You, *n)
            }
            StaticCond::DrawnMoreThan(n) => at_least(TurnEvent::Drew, TurnWho::You, n + 1),
            StaticCond::HandFewerThan(n) => StaticCondition::CardsInHand {
                n: n.saturating_sub(1),
                at_most: true,
            },
            StaticCond::ActivatedThisTurn(n) => StaticCondition::ActivatedThisTurn(*n),
            StaticCond::HandExactly(n) => StaticCondition::HandExactly(*n),
            StaticCond::CardsInHand { n, at_most, .. } => StaticCondition::CardsInHand {
                n: *n,
                at_most: *at_most,
            },
            StaticCond::NoCardInHand(f) => StaticCondition::NoCardInHand(self.filter(f)),
            StaticCond::EachHandEmpty => StaticCondition::EachHandEmpty,
            StaticCond::LibraryAtMost(n) => StaticCondition::LibraryAtMost(*n),
            StaticCond::PlayerCombatDamageThisTurn(n) => StaticCondition::Or(
                Box::new(at_least(TurnEvent::CombatDamageTaken, TurnWho::You, *n)),
                Box::new(at_least(
                    TurnEvent::CombatDamageTaken,
                    TurnWho::Opponent,
                    *n,
                )),
            ),
            StaticCond::YouDamageThisTurn(n) => StaticCondition::Happened {
                count: antikythera_core::card::TurnCount::of(TurnEvent::DamageTaken, TurnWho::You),
                cmp: antikythera_core::card::Cmp::AtLeast,
                n: *n,
            },
            StaticCond::OpponentDamageThisTurn(n) => StaticCondition::Happened {
                count: antikythera_core::card::TurnCount::of(
                    TurnEvent::DamageTaken,
                    TurnWho::Opponent,
                ),
                cmp: antikythera_core::card::Cmp::AtLeast,
                n: *n,
            },
            StaticCond::GraveyardCards {
                filter, at_least, ..
            } => StaticCondition::GraveyardCards {
                filter: self.filter(filter),
                at_least: *at_least,
            },
            StaticCond::Not(a) => StaticCondition::Not(Box::new(self.static_cond(a))),
            StaticCond::ThatPlayer { cond, .. } => {
                let inner = match &**cond {
                    // "if that player had another land enter the
                    // battlefield under their control this turn" (Tunnel
                    // Ignus, on that land entering): two or more, the
                    // triggering land one of them.
                    StaticCond::EnteredWith { filter, .. } => {
                        let f = Filter {
                            relation: antikythera_core::card::Relation::Any,
                            ..filter.clone()
                        };
                        listed(TurnEvent::Entered, self.filter(&f), 2, false)
                    }
                    c => self.static_cond(c),
                };
                StaticCondition::ThatPlayer(Box::new(inner))
            }
            StaticCond::RingBearer { this, not } => {
                let c = StaticCondition::RingBearer { source: *this };
                if *not {
                    StaticCondition::Not(Box::new(c))
                } else {
                    c
                }
            }
            StaticCond::DamageDealtToItAtLeast(n) => StaticCondition::CountAtLeast(
                Box::new(antikythera_core::card::CountExpr::SourceDamage),
                *n,
            ),
            StaticCond::OnBattlefieldExactly { filter, n } => {
                let f = self.filter(filter);
                StaticCondition::And(
                    Box::new(StaticCondition::OnBattlefield {
                        filter: f.clone(),
                        at_least: *n,
                    }),
                    Box::new(StaticCondition::Not(Box::new(
                        StaticCondition::OnBattlefield {
                            filter: f,
                            at_least: n + 1,
                        },
                    ))),
                )
            }
            StaticCond::Was(f) => self.static_cond(&StaticCond::Is(f.clone())),
            StaticCond::OpponentHasMoreBy { what, by } => StaticCondition::OpponentHasMoreBy {
                what: *what,
                by: *by,
            },
            StaticCond::MoreThanEach(w) => StaticCondition::MoreThanEach(*w),
            StaticCond::OnlyInGraveyard(f) => {
                let f = self.filter(f);
                StaticCondition::And(
                    Box::new(StaticCondition::SourceIs(f.clone())),
                    Box::new(StaticCondition::Not(Box::new(
                        StaticCondition::GraveyardCards {
                            filter: f,
                            at_least: 2,
                        },
                    ))),
                )
            }
            StaticCond::TargetControllerPoison { n, at_least } => {
                StaticCondition::TargetControllerPoison {
                    n: *n,
                    at_least: *at_least,
                }
            }
            StaticCond::YouDefending => StaticCondition::YouDefending,
            StaticCond::EnchantedOrEquipped => StaticCondition::Or(
                Box::new(StaticCondition::SourceEnchanted),
                Box::new(StaticCondition::SourceEquipped),
            ),
            StaticCond::PlayedLandThisTurn => StaticCondition::PlayedLandThisTurn,
            StaticCond::SharedCreatureType(n) => StaticCondition::SharedCreatureType(*n),
            StaticCond::FullParty => StaticCondition::CountAtLeast(
                Box::new(self.count_expr(&crate::ast::CountExpr::Party)),
                4,
            ),
            StaticCond::YourLibraryAtLeast(n) => StaticCondition::YourLibraryAtLeast(*n),
            StaticCond::AnyGraveyardAtLeast { n, .. } => StaticCondition::AnyGraveyardAtLeast(*n),
            StaticCond::EachPlayerLifeAtMost(n) => StaticCondition::EachPlayerLifeAtMost(*n),
            StaticCond::OpponentOwnsCardInExile => StaticCondition::OpponentOwnsCardInExile,
            StaticCond::GraveyardFewerThan { filter, n } => {
                StaticCondition::Not(Box::new(StaticCondition::GraveyardCards {
                    filter: self.filter(filter),
                    at_least: *n,
                }))
            }
            // `FlashBehold` only as `flash if` (compiled there); elsewhere
            // as `FlashPay`.
            StaticCond::FlashPay(_) | StaticCond::FlashBehold => {
                StaticCondition::Not(Box::new(StaticCondition::SorceryTiming))
            }
            StaticCond::Or(a, b) | StaticCond::OrIf(a, b) => {
                StaticCondition::Or(Box::new(self.static_cond(a)), Box::new(self.static_cond(b)))
            }
            StaticCond::And(a, b) => {
                StaticCondition::And(Box::new(self.static_cond(a)), Box::new(self.static_cond(b)))
            }
            StaticCond::CastBoth(both) => {
                let (a, b) = &**both;
                let cast = |c: &mut Self, f: &Filter| cast_this_turn(c.filter(f), 1, false);
                StaticCondition::And(Box::new(cast(self, a)), Box::new(cast(self, b)))
            }
            StaticCond::CreaturesDied { n, who } => at_least(TurnEvent::Died, *who, *n),
            StaticCond::OpponentMoreLands => StaticCondition::OpponentMoreLands,
            // `YouHaveLess` is the same condition worded from your side.
            StaticCond::OpponentHasMore(w) | StaticCond::YouHaveLess(w) => {
                StaticCondition::OpponentHasMore(*w)
            }
            StaticCond::PlayerHand { who, n, at_most } => StaticCondition::PlayerHand {
                who: *who,
                n: *n,
                at_most: *at_most,
            },
            StaticCond::PlayerMoreHand(w) => StaticCondition::PlayerMoreHand(*w),
            StaticCond::ThatFewerLands => StaticCondition::ThatFewerLands,
            StaticCond::EachGreatestPowerYours => StaticCondition::EachGreatestPowerYours,
            StaticCond::TriggerHadYourAura => StaticCondition::TriggerHadYourAura,
            StaticCond::TargetControllerNoOtherCreatures => {
                StaticCondition::TargetControllerNoOtherCreatures
            }
            StaticCond::ThatOpponentHand(n) => StaticCondition::And(
                Box::new(StaticCondition::ThatIsOpponent),
                Box::new(StaticCondition::PlayerHand {
                    who: antikythera_core::card::HandPlayer::That,
                    n: *n,
                    at_most: false,
                }),
            ),
            StaticCond::EachBasicTypeAndColor => {
                let creatures = crate::ast::Filter {
                    who: Some(Who::You),
                    types: vec![antikythera_core::card::CardType::Creature],
                    ..crate::ast::Filter::default()
                };
                StaticCondition::And(
                    Box::new(StaticCondition::BasicLandTypes(5)),
                    Box::new(StaticCondition::CountAtLeast(
                        Box::new(self.count_expr(&crate::ast::CountExpr::ColorsAmong(creatures))),
                        5,
                    )),
                )
            }
            StaticCond::ThatCompared { what, you_more } => StaticCondition::ThatCompared {
                what: *what,
                you_more: *you_more,
            },
            StaticCond::LibraryEmpty | StaticCond::NoCardsInLibrary => {
                StaticCondition::LibraryEmpty
            }
            // CR 702.185: any player's.
            StaticCond::Void => StaticCondition::Or(
                Box::new(StaticCondition::happened(
                    TurnEvent::NonlandLeft,
                    TurnWho::Anyone,
                )),
                Box::new(StaticCondition::happened(
                    TurnEvent::Warped,
                    TurnWho::Anyone,
                )),
            ),
            StaticCond::NotYourMainPhase => StaticCondition::NotYourMainPhase,
            StaticCond::NotCastFromHand => {
                StaticCondition::NotCastFrom(antikythera_core::state::Zone::Hand)
            }
            StaticCond::WasntCastFromHand => StaticCondition::Not(Box::new(
                StaticCondition::CastFrom(antikythera_core::state::Zone::Hand),
            )),
            StaticCond::WasCast | StaticCond::WasCastPassive => StaticCondition::WasCast,
            StaticCond::FirstSpellThisGame => StaticCondition::FirstSpellThisGame,
            StaticCond::DifferentlyNamedAtLeast(f, n) => {
                let f = self.filter(f).who(antikythera_core::card::Who::You);
                StaticCondition::CountAtLeast(
                    Box::new(antikythera_core::card::CountExpr::DifferentlyNamed(f)),
                    *n,
                )
            }

            StaticCond::CameFrom { zone, wording } => StaticCondition::CameFrom {
                zone: *zone,
                wording: *wording,
            },
            StaticCond::PutAnyCounterThisTurn => {
                StaticCondition::happened(TurnEvent::CountersOnCreatureBy, TurnWho::You)
            }
            StaticCond::AttackedWithAtLeast(f, n) => {
                listed(TurnEvent::Attacked, self.filter(f), *n, false)
            }
            StaticCond::TotalToughness(n) => StaticCondition::TotalToughness(*n),
            StaticCond::OpponentGraveyard(n) => StaticCondition::OpponentGraveyard(*n),
            StaticCond::DefenderGraveyard(n) => StaticCondition::DefenderGraveyard(*n),
            StaticCond::ManaValuesInGraveyard(n) => StaticCondition::ManaValuesInGraveyard(*n),
            StaticCond::OpponentControls { filter, at_least } => {
                StaticCondition::OpponentControls {
                    filter: self.filter(filter),
                    at_least: *at_least,
                }
            }
            StaticCond::Is(filter)
            | StaticCond::IsNoun(_, filter)
            | StaticCond::IsNamed(filter) => StaticCondition::SourceIs(self.filter(filter)),
            // Any permanent: the source on the battlefield, the same
            // object.
            StaticCond::StillOnBattlefield => StaticCondition::SourceOnBattlefield,
            StaticCond::EnteredUnderYourControl => StaticCondition::ItEnteredUnderYourControl,
            StaticCond::CardIs(f) => StaticCondition::TriggerIs(self.filter(f)),
            StaticCond::TriggerPowerGreater => {
                StaticCondition::TriggerIs(antikythera_core::card::ObjFilter {
                    same: Some(antikythera_core::card::Same {
                        of: antikythera_core::card::SameOf::Source,
                        what: antikythera_core::card::SameWhat::GreaterPower,
                    }),
                    ..antikythera_core::card::ObjFilter::default()
                })
            }
            StaticCond::Isnt(f) => StaticCondition::SourceIs(self.filter(&Filter {
                not_types: f.types.clone(),
                ..Filter::default()
            })),
            StaticCond::IsntToken => StaticCondition::SourceIs(self.filter(&Filter {
                status: antikythera_core::card::StatusQuals {
                    token: Some(false),
                    ..Default::default()
                },
                ..Filter::default()
            })),
            StaticCond::Modified => StaticCondition::SourceModified,
            StaticCond::AttackingAlone => StaticCondition::SourceAttackingAlone,
            StaticCond::AttackedOrBlocked => StaticCondition::SourceAttackedOrBlocked,
            StaticCond::AttackedTotalPower(n) => StaticCondition::AttackedTotalPower(*n),
            StaticCond::Blocked => StaticCondition::SourceBlocked,
            StaticCond::BeingBlocked => StaticCondition::SourceBeingBlocked,
            StaticCond::AttachedIs(filter) => StaticCondition::AttachedIs(self.filter(filter)),
            StaticCond::AttachedInCombatWith(filter) => {
                StaticCondition::AttachedInCombatWith(self.filter(filter))
            }
            StaticCond::CastThisTurn {
                filter,
                at_least,
                other,
            } => cast_this_turn(self.filter(filter), *at_least, *other),
            StaticCond::CastFrom(z) => StaticCondition::CastFrom(*z),
            StaticCond::CastSelfNamedThisGame => {
                self.pool
                    .note_history(antikythera_core::card::CardPool::HISTORY_CAST_NAMES);
                StaticCondition::CastSelfNamedThisGame
            }
            StaticCond::LostLifeThisTurn { gained } => {
                let lost = StaticCondition::happened(TurnEvent::LifeLost, TurnWho::You);
                if *gained {
                    StaticCondition::And(
                        Box::new(lost),
                        Box::new(StaticCondition::happened(
                            TurnEvent::LifeGained,
                            TurnWho::You,
                        )),
                    )
                } else {
                    lost
                }
            }
            StaticCond::GainedLifeThisTurn { or_lost } => {
                let gained = StaticCondition::happened(TurnEvent::LifeGained, TurnWho::You);
                if *or_lost {
                    StaticCondition::Or(
                        Box::new(gained),
                        Box::new(StaticCondition::happened(TurnEvent::LifeLost, TurnWho::You)),
                    )
                } else {
                    gained
                }
            }
            StaticCond::SourceHistory { what, not } => {
                use antikythera_core::card::{CardPool, SourceHistory as H};
                match what {
                    H::CountersPut { .. } => self.pool.note_history(CardPool::HISTORY_COUNTERS),
                    H::DealtDamage { .. } => self.pool.note_history(CardPool::HISTORY_DAMAGE),
                    H::EnteredThisTurn
                    | H::AttackedThisCombat
                    | H::DamagedOpponentThisTurn
                    | H::AttackedOrBlockedThisTurn
                    | H::AttackedThisTurn => {}
                }
                let c = StaticCondition::SourceHistory(*what);
                if *not {
                    StaticCondition::Not(Box::new(c))
                } else {
                    c
                }
            }
            StaticCond::EarlyTurn => StaticCondition::EarlyTurn(3),
            StaticCond::SourceExiled => StaticCondition::SourceExiled,
            StaticCond::SourceSuspended => StaticCondition::SourceSuspended,
            StaticCond::SourceInGraveyard => StaticCondition::SourceInGraveyard,
            StaticCond::SourceOnBattlefield => StaticCondition::ThisOnBattlefield,
            StaticCond::OpponentNoncombatLastTurn => StaticCondition::OpponentNoncombatLastTurn,
            StaticCond::CreatureEnteredLastTurn => StaticCondition::CreatureEnteredLastTurn,
            StaticCond::LostLifeLastTurn { opponent } => {
                StaticCondition::LostLifeLastTurn(if *opponent {
                    TurnWho::Opponent
                } else {
                    TurnWho::You
                })
            }
            // "a player lost 4 or more life": any one player's total, you
            // or an opponent (`TurnWho::Anyone` would sum them).
            StaticCond::LifeLostAtLeast {
                who: TurnWho::Anyone,
                n,
            } => StaticCondition::Or(
                Box::new(at_least(TurnEvent::LifeLost, TurnWho::You, *n)),
                Box::new(at_least(TurnEvent::LifeLost, TurnWho::Opponent, *n)),
            ),
            StaticCond::LifeLostAtLeast { who, n } => at_least(TurnEvent::LifeLost, *who, *n),
            StaticCond::AllFourBent => all_four_bent(),
            StaticCond::ACardExiledThisTurn => StaticCondition::Happened {
                count: crate::ast::Tally::Exiled.count(),
                cmp: antikythera_core::card::Cmp::AtLeast,
                n: 1,
            },
            StaticCond::Tally { what, n } => {
                if *what == crate::ast::Tally::OpponentExcessDamaged {
                    self.pool
                        .note_history(antikythera_core::card::CardPool::HISTORY_EXCESS);
                }
                StaticCondition::Happened {
                    count: what.count(),
                    cmp: antikythera_core::card::Cmp::AtLeast,
                    n: *n,
                }
            }
            StaticCond::DescendedThisTurn => {
                StaticCondition::happened(TurnEvent::Descended, TurnWho::You)
            }
            StaticCond::PlayedNotFromHandThisTurn => {
                StaticCondition::happened(TurnEvent::PlayedNotFromHand, TurnWho::You)
            }
            // The Nth: exactly N - 1 cast before it.
            StaticCond::SpellNumber(n) => StaticCondition::Happened {
                count: TurnCount::of(TurnEvent::Cast, TurnWho::You),
                cmp: antikythera_core::card::Cmp::Exactly,
                n: n.saturating_sub(1),
            },
            StaticCond::SurveilledThisTurn => {
                StaticCondition::happened(TurnEvent::Surveilled, TurnWho::You)
            }
            StaticCond::ScriedOrSurveilledThisTurn => StaticCondition::Or(
                Box::new(StaticCondition::happened(TurnEvent::Scried, TurnWho::You)),
                Box::new(StaticCondition::happened(
                    TurnEvent::Surveilled,
                    TurnWho::You,
                )),
            ),
            StaticCond::CreaturesEnteredThisTurn { n, opponent } => at_least(
                TurnEvent::CreatureEntered,
                if *opponent {
                    TurnWho::Opponent
                } else {
                    TurnWho::You
                },
                u32::from(*n),
            ),
            StaticCond::CounterPutThisTurn => {
                StaticCondition::happened(TurnEvent::PlusCountersOn, TurnWho::You)
            }
            StaticCond::FaceDownEnteredThisTurn | StaticCond::FaceDownPermanentEnteredThisTurn => {
                StaticCondition::happened(TurnEvent::FaceDownEntered, TurnWho::You)
            }
            StaticCond::TurnedFaceUpThisTurn => {
                StaticCondition::happened(TurnEvent::TurnedFaceUp, TurnWho::You)
            }
            StaticCond::CreatureEnteredThisTurn { other } => StaticCondition::Happened {
                count: TurnCount {
                    other: *other,
                    ..TurnCount::of(TurnEvent::CreatureEntered, TurnWho::You)
                },
                cmp: antikythera_core::card::Cmp::AtLeast,
                n: 1,
            },
            StaticCond::NonlandEnteredThisTurn(n) => {
                at_least(TurnEvent::NonlandEntered, TurnWho::You, *n)
            }
            // A permanent of any player's, as it last existed.
            StaticCond::PutIntoGraveyardThisTurn(t) => StaticCondition::Happened {
                count: TurnCount {
                    types: TypeSet::of(t.iter().copied()),
                    ..TurnCount::of(TurnEvent::ToGraveyard, TurnWho::Anyone)
                },
                cmp: antikythera_core::card::Cmp::AtLeast,
                n: 1,
            },
            // A permanent the controller owned (`ToGraveyard` is logged by
            // owner).
            StaticCond::PutIntoYourGraveyardThisTurn(t) => StaticCondition::Happened {
                count: TurnCount {
                    types: TypeSet::of(t.iter().copied()),
                    ..TurnCount::of(TurnEvent::ToGraveyard, TurnWho::You)
                },
                cmp: antikythera_core::card::Cmp::AtLeast,
                n: 1,
            },
            StaticCond::DiscardedThisTurn => {
                StaticCondition::happened(TurnEvent::Discarded, TurnWho::You)
            }
            StaticCond::Night => StaticCondition::Night,
            StaticCond::LifeGainedThisTurn(n) => at_least(TurnEvent::LifeGained, TurnWho::You, *n),
            StaticCond::CrimeThisTurn => StaticCondition::happened(TurnEvent::Crime, TurnWho::You),
            StaticCond::YourMainPhase => StaticCondition::YourMainPhase,
            StaticCond::YourCombatPhase => StaticCondition::YourCombatPhase,
            StaticCond::FirstCombatPhase => StaticCondition::FirstCombatPhase,
            StaticCond::FirstEndStep => StaticCondition::FirstEndStep,
            StaticCond::FirstUpkeep => StaticCondition::FirstUpkeep,
            StaticCond::NotBeingDeclaredAttacker => StaticCondition::NotBeingDeclaredAttacker,
            StaticCond::SourceDamagedThatPlayer(n) => StaticCondition::SourceDamagedThatPlayer(*n),
            StaticCond::HostCombatDamagedCreature { not: false } => {
                StaticCondition::HostCombatDamagedCreature
            }
            StaticCond::HostCombatDamagedCreature { not: true } => {
                StaticCondition::Not(Box::new(StaticCondition::HostCombatDamagedCreature))
            }
            StaticCond::PutCounterThisTurn => {
                StaticCondition::happened(TurnEvent::PlusCountersBy, TurnWho::You)
            }
            StaticCond::NthResolution { n, .. } => StaticCondition::NthResolution(*n),
            StaticCond::OpponentNoncombatDamagedThisTurn { .. } => {
                StaticCondition::happened(TurnEvent::NoncombatDamaged, TurnWho::Opponent)
            }
            StaticCond::LeftGraveyardThisTurn => {
                StaticCondition::happened(TurnEvent::LeftGraveyard, TurnWho::You)
            }
            StaticCond::CardToGraveyardThisTurn(t) => {
                of_types(TurnEvent::CardToGraveyard, TypeSet::of(t.iter().copied()))
            }
            // No types: any permanent.
            StaticCond::SacrificedThisTurn(t) if t.is_empty() => of_types(
                TurnEvent::Sacrificed,
                TypeSet::of([
                    antikythera_core::card::CardType::Artifact,
                    antikythera_core::card::CardType::Battle,
                    antikythera_core::card::CardType::Creature,
                    antikythera_core::card::CardType::Enchantment,
                    antikythera_core::card::CardType::Land,
                    antikythera_core::card::CardType::Planeswalker,
                ]),
            ),
            StaticCond::SacrificedThisTurn(t) => {
                of_types(TurnEvent::Sacrificed, TypeSet::of(t.iter().copied()))
            }
            // Judged on the permanents as they last existed.
            StaticCond::SacrificedWith { filter, n, .. } => listed(
                TurnEvent::Sacrificed,
                self.filter(filter),
                n.unwrap_or(1),
                false,
            ),
            StaticCond::MoreCardsInHand => StaticCondition::MoreCardsInHand,
            // One opponent (two-player games).
            StaticCond::FewerCreaturesThanEach => {
                StaticCondition::OpponentHasMore(antikythera_core::card::MoreWhat::Creatures)
            }
            StaticCond::OpponentPoison(n) => StaticCondition::OpponentPoison(*n),
            StaticCond::OwnCardInExile => StaticCondition::OwnCardInExile,
            StaticCond::OwnInExile(f) => StaticCondition::OwnInExile(self.filter(f)),
            StaticCond::ExiledWith(n) => StaticCondition::ExiledWith(*n),
            StaticCond::ExiledWithAny => StaticCondition::ExiledWith(1),
            StaticCond::TypesExiledWith(n) => StaticCondition::TypesExiledWith(*n),
            // `ExiledWithSameKeyword` is compiled by the card loop
            // (`Modification::ExiledKeywords`).
            StaticCond::ExiledWithShareType | StaticCond::ExiledWithSameKeyword => {
                StaticCondition::ExiledWithShareType
            }
            StaticCond::Monarch => StaticCondition::Monarch,
            StaticCond::CompletedDungeon => StaticCondition::CompletedDungeon,
            StaticCond::CityBlessing => StaticCondition::CityBlessing,
            StaticCond::NoExtraTurnBegun => StaticCondition::NoExtraTurnBegun,
            StaticCond::ExtraTurn => StaticCondition::ExtraTurn,
            StaticCond::EnduringStory => StaticCondition::EnduringStory,
            StaticCond::NoEnduringStory => StaticCondition::NoEnduringStory,
            StaticCond::MaxSpeed => StaticCondition::MaxSpeed,
            StaticCond::DidntCastThisTurn => none_cast(false),
            StaticCond::NoSpellsCastThisTurn { from_hand } => none_cast(*from_hand),
            StaticCond::TotalPower(n) => StaticCondition::TotalPower(*n),
            StaticCond::DifferentPowers(n) => StaticCondition::DifferentPowers(*n),
            StaticCond::During(t) => StaticCondition::During(*t),
            StaticCond::ManaSpent {
                kind,
                at_least,
                that,
            } => StaticCondition::ManaSpent {
                kind: *kind,
                at_least: *at_least,
                that: *that,
            },
            StaticCond::ActivationSpent { kind, n, exactly } => StaticCondition::ActivationSpent {
                kind: *kind,
                n: *n,
                exactly: *exactly,
            },
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per count
    fn count_expr(&mut self, c: &crate::ast::CountExpr) -> antikythera_core::card::CountExpr {
        use crate::ast::CountExpr as A;
        use antikythera_core::card::CountExpr as C;
        match c {
            A::Permanents(f) => C::Permanents(self.filter(f)),
            A::LibraryTop => C::LibraryTop,
            A::Domain => C::Domain,
            A::CardsInHand => C::CardsInHand,
            A::CardsInGraveyard(f) => C::CardsInGraveyard(f.as_ref().map(|f| self.filter(f))),
            A::SourcePower => C::SourcePower,
            // Read only as `sized` (`Num::ThatMuch`, the batch's power).
            A::BatchPower => C::TriggerStat(antikythera_core::card::Stat::Power),
            A::TargetStat { n, toughness, .. } if self.tmap.delayed_about == Some(*n) => {
                C::TriggerStat(if *toughness {
                    antikythera_core::card::Stat::Toughness
                } else {
                    antikythera_core::card::Stat::Power
                })
            }
            A::TargetStat { n, toughness, .. } => C::TargetStat {
                n: target_index(self.tmap, *n),
                toughness: *toughness,
            },
            A::Life => C::Life,
            A::Speed => C::Speed,
            A::ThoseStillExiled => C::ThoseStillExiled,
            A::Their(what) | A::ThatPlayers(what) => C::Their(*what),
            A::ChosenHand { their } => C::ChosenHand { their: *their },
            A::TheyLostThisTurn => C::Their(antikythera_core::card::PlayerCount::LifeLostThisTurn),
            A::OpponentsControlledThisWay { verb, filter } => C::OpponentsControlledThisWay {
                verb: *verb,
                filter: self.filter(filter),
            },
            A::PlayersDidntDiscard { n, filter, .. } => C::PlayersDidntDiscard {
                n: *n,
                filter: filter.as_ref().map(|f| self.filter(f)),
            },
            A::Times(n, inner) => C::Times(*n, Box::new(self.count_expr(inner))),
            A::Divided { by, up, inner } => C::Divided {
                by: *by,
                up: *up,
                inner: Box::new(self.count_expr(inner)),
            },
            A::CardsInGraveyards { filter, .. } => {
                C::CardsInAllGraveyards(filter.as_ref().map(|f| self.filter(f)))
            }
            A::Plus { n, inner, .. } => C::Plus(*n, Box::new(self.count_expr(inner))),
            A::Difference { n, inner } => C::Difference(*n, Box::new(self.count_expr(inner))),
            A::Minus { a, b, .. } => {
                C::Minus(Box::new(self.count_expr(a)), Box::new(self.count_expr(b)))
            }
            A::Const { n, .. } => C::Const(*n),
            A::HighestLife | A::HighestLifeAll => C::HighestLife,
            A::AllHands => C::Sum(Box::new(C::CardsInHand), Box::new(C::CardsInOpponentsHands)),
            A::TargetPowerDeclared { n, .. } => C::TargetStat {
                n: target_index(self.tmap, *n),
                toughness: false,
            },
            A::OpponentMostCards => C::OpponentMostCards,
            A::AttachedToThem(f) => C::AttachedToEnchantedPlayer(self.filter(f)),
            A::HighestOpponentLife | A::MostLifeOpponentLife => C::HighestOpponentLife,
            A::MostControlled(f) => C::MostControlled(self.filter(f)),
            A::MostThisWay(verb) => C::MostThisWay(*verb),
            A::AmassedPower => C::CreatedStat(antikythera_core::card::Stat::Power),
            A::GraveyardSymbols(c) => C::GraveyardSymbols(ColorSet::of([*c])),
            A::MovedSymbols { color, verb, .. } => C::MovedSymbols {
                verb: *verb,
                colors: ColorSet::of([*color]),
            },
            A::RevealedSymbols { color, .. } => C::RevealedSymbols(ColorSet::of([*color])),
            A::DifferentManaCosts(f) => C::DifferentManaCosts(f.as_ref().map(|f| self.filter(f))),
            A::DiscardedByTarget(n) => C::HappenedTo {
                count: TurnCount::of(TurnEvent::Discarded, TurnWho::You),
                target: Some(target_index(self.tmap, *n)),
            },
            A::TheirGraveyardOf { n, filter } => C::TargetPlayerCards {
                n: target_index(self.tmap, *n),
                graveyard: true,
                controller: false,
                filter: filter.as_ref().map(|f| self.filter(f)),
            },
            A::CardsInOpponentsHands => C::CardsInOpponentsHands,
            A::CardTypesInOpponentsGraveyards => C::CardTypesInOpponentsGraveyards,
            A::TargetPlayerCards {
                n,
                graveyard,
                controller,
                filter,
            } => C::TargetPlayerCards {
                n: target_index(self.tmap, *n),
                graveyard: *graveyard,
                controller: *controller,
                filter: filter.as_ref().map(|f| self.filter(f)),
            },
            A::ThisWay { verb, filter } => {
                C::ThisWay(*verb, filter.as_ref().map(|f| self.filter(f)))
            }
            A::CardsExiledThisWay(f) => C::ThisWay(
                antikythera_core::card::ThisWay::Exiled,
                Some(self.filter(f)),
            ),
            A::RevealedInIt(f) => C::ThisWay(
                antikythera_core::card::ThisWay::Revealed,
                Some(self.filter(f)),
            ),
            A::LifeLostThisWay => C::LifeLostThisWay,
            A::ChosenNumber => C::ChosenNumber,
            A::Votes { index, .. } => C::Votes(*index),
            A::BlockingIt { beyond } => C::BlockingIt { beyond: *beyond },
            A::GreatestPower(f) => C::GreatestPower(self.filter(f)),
            A::DifferentlyNamed(f) => C::DifferentlyNamed(self.filter(f)),
            A::MostSameNamed(f) => C::MostSameNamed(self.filter(f)),
            A::Devoured(f) => C::Devoured(self.filter(f)),
            A::Convoked => C::Convoked,
            A::Party => {
                // CR 700.8: "up to one each of Cleric, Rogue, Warrior, and
                // Wizard".
                let role = |c: &mut Self, name: &str| {
                    antikythera_core::card::ObjFilter::creatures()
                        .who(Who::You)
                        .subtype(c.pool.subtype(name))
                };
                C::Party(Box::new([
                    role(self, "Cleric"),
                    role(self, "Rogue"),
                    role(self, "Warrior"),
                    role(self, "Wizard"),
                ]))
            }
            A::GreatestManaValue => C::GreatestManaValue,
            A::CardsDrawnThisTurn => C::Happened(TurnCount::of(TurnEvent::Drew, TurnWho::You)),
            A::SpellsCastThisTurn { other } => C::Happened(TurnCount {
                other: *other,
                ..TurnCount::of(TurnEvent::Cast, TurnWho::You)
            }),
            A::AnySpellsCastThisTurn { other } => C::Happened(TurnCount {
                other: *other,
                ..TurnCount::of(TurnEvent::Cast, TurnWho::Anyone)
            }),
            A::OtherInstantSorceryCast { before } => C::OtherInstantSorceryCast { before: *before },
            A::InstantSorceryCastThisTurn => C::InstantSorceryCastThisTurn,
            A::SourceToughness => C::SourceToughness,
            A::TargetManaValue { n, .. } if self.tmap.delayed_about == Some(*n) => {
                C::TriggerStat(antikythera_core::card::Stat::ManaValue)
            }
            A::TargetManaValue { n, .. } => C::TargetManaValue(target_index(self.tmap, *n)),
            A::CardManaValue(_) => C::CardManaValue,
            A::ExiledCardManaValue | A::CraftCardManaValue => C::ExiledCardManaValue,
            A::CardYouExiledStat(s) => C::MovedStat {
                verb: antikythera_core::card::ThisWay::Exiled,
                stat: *s,
                greatest: false,
                total: false,
            },
            A::CraftTotal(s) | A::ExiledCardStat(s) | A::ExiledCreatureCardStat(s) => {
                C::ExiledStat(*s)
            }
            A::CraftColors => C::ExiledColors,
            A::ColorsAmongPermanents => C::ColorsAmongPermanents,
            A::SpentColors(crate::ast::SpentOf::That) => C::ThatSpellSpentColors,
            A::ThatSpellX => C::ThatSpellX,
            A::ModesChosen => C::ModesChosen,
            A::TimesResolved => C::TimesResolved,
            A::ThatSpellSymbols(c) => {
                C::ThatSpellSymbols(antikythera_core::mana::ColorSet::of([*c]))
            }
            A::SpentColors(_) => C::SpentColors,
            A::ManaSpent { that: false } | A::ManaSpentThis => C::SpentTotal,
            A::ManaSpent { that: true } => C::ThatSpellSpent,
            A::TimesKicked => C::TimesKicked,
            A::TimesMutated => C::TimesMutated,
            A::ThatSpellKicks => C::ThatSpellKicks,
            A::EnergyPaid => C::EnergyPaid,
            A::SpentTreasure => C::SpentTreasure,
            A::SpentCave => C::SpentCave,
            A::SpentSnow => C::SpentSnow,
            A::SpentPairs { color, .. } => C::SpentPairs(*color),
            A::DevotionChosen => C::DevotionChosen,
            A::UnspentMana(c) => C::UnspentMana(*c),
            A::CardsInOpponentsGraveyards(f) => {
                C::CardsInOpponentsGraveyards(f.as_ref().map(|f| self.filter(f)))
            }
            A::ExiledWith(f) => C::ExiledWith(f.as_ref().map(|f| self.filter(f))),
            A::LastChosen => C::LastChosen,
            A::CardsInExile {
                filter,
                graveyard,
                mana_value,
            } => C::CardsInExile {
                filter: filter.as_ref().map(|f| self.filter(f)),
                graveyard: *graveyard,
                mana_value: *mana_value,
            },
            A::OpponentsAttacked => C::OpponentsAttacked,
            A::Players { opponents } => C::Players {
                opponents: *opponents,
            },
            A::CardsInLibrary => C::CardsInLibrary,
            A::OpponentsPoison => C::OpponentsPoison,
            A::ItsColors => C::ItsColors,
            A::ItsManaValue => C::ItsManaValue,
            A::ItsCounters(k) => C::ItsCounters(*k),
            A::ItsSymbols(c) => C::ItsSymbols(ColorSet::of([*c])),
            A::SharesTypeWithIt { filter, .. } => C::SharesTypeWithIt(self.filter(filter)),
            // CR 119.3: damage to a player is life loss too.
            A::LifeLostBy { all } => C::Happened(TurnCount::of(
                TurnEvent::LifeLost,
                if *all {
                    TurnWho::Anyone
                } else {
                    TurnWho::Opponents
                },
            )),
            A::DamageToTarget { n, .. } => C::HappenedTo {
                count: TurnCount::of(TurnEvent::DamageTaken, TurnWho::You),
                target: Some(target_index(self.tmap, *n)),
            },
            A::DamageToOpponentsThisTurn => {
                C::Happened(TurnCount::of(TurnEvent::DamageTaken, TurnWho::Opponents))
            }
            // CR 120.2: damage is combat damage or noncombat damage.
            A::NoncombatDamageToOpponentsThisTurn => C::Minus(
                Box::new(C::Happened(TurnCount::of(
                    TurnEvent::DamageTaken,
                    TurnWho::Opponents,
                ))),
                Box::new(C::Happened(TurnCount::of(
                    TurnEvent::CombatDamageTaken,
                    TurnWho::Opponents,
                ))),
            ),
            // Only the active player declares attackers (CR 508.1).
            A::AttackedWithThisTurn => {
                C::Happened(TurnCount::of(TurnEvent::Attacked, TurnWho::You))
            }
            A::AndOr(inner) => self.count_expr(inner),
            // Judged on the creatures as they last existed (CR 700.4).
            A::DiedThisTurn(f) => C::Happened(TurnCount {
                filter: Some(Box::new(self.filter(f))),
                ..TurnCount::of(TurnEvent::Died, TurnWho::Anyone)
            }),
            A::GreatestPowerInGraveyard(f) => C::GreatestPowerInGraveyard(self.filter(f)),
            A::TriggerStat { stat, .. } | A::DiedStat(stat) | A::TheSpellStat(stat) => {
                C::TriggerStat(*stat)
            }
            A::AttachedStat(stat) => C::AttachedStat(*stat),
            A::MovedStat {
                effect: true, stat, ..
            } => C::CardStat(*stat),
            // "the power of the creature tapped this way" (Impelled Giant):
            // the one creature its cost tapped, read as a total so that
            // station's toughness rule (Tapestry Warden) doesn't apply.
            A::MovedStat {
                verb: antikythera_core::card::ThisWay::Tapped,
                stat,
                long: true,
                ..
            } => C::MovedStat {
                verb: antikythera_core::card::ThisWay::Tapped,
                stat: *stat,
                greatest: false,
                total: true,
            },
            A::MovedStat { verb, stat, .. } => C::MovedStat {
                verb: *verb,
                stat: *stat,
                greatest: false,
                total: false,
            },
            A::GreatestThisWay { verb, stat } | A::GreatestAmongThe { verb, stat } => {
                C::MovedStat {
                    verb: *verb,
                    stat: *stat,
                    greatest: true,
                    total: false,
                }
            }
            A::TotalThisWay { verb, stat } => C::MovedStat {
                verb: *verb,
                stat: *stat,
                greatest: false,
                total: true,
            },
            A::TargetHand(n) | A::TargetHandTheir(n) | A::TargetHandDeclared { n, .. } => {
                C::TargetHand(target_index(self.tmap, *n))
            }
            A::GreatestToughness(f) => C::GreatestToughness(self.filter(f)),
            A::GreatestPowerOrToughness(f) => C::GreatestPowerOrToughness(self.filter(f)),
            A::Sum(a, b) => C::Sum(Box::new(self.count_expr(a)), Box::new(self.count_expr(b))),
            A::LifeLostThisTurn => C::Happened(TurnCount::of(TurnEvent::LifeLost, TurnWho::You)),
            A::DamageThisWay { excess, .. } => C::DamageThisWay { excess: *excess },
            A::CardTypesInGraveyards => C::CardTypesInAllGraveyards,
            A::DiscoveredMv => C::DiscoveredMv,
            A::CounteredThisWay | A::CounteredSpellsThisWay => C::CounteredThisWay,
            A::SourceCounters { kind, .. } => C::SourceCounters(*kind),
            // CR 306.5b: its loyalty is its loyalty counters.
            A::SourceLoyalty => C::SourceCounters(antikythera_core::card::CounterKind::Loyalty),
            A::TargetLoyalty(n) => C::TargetLoyalty(target_index(self.tmap, *n)),
            A::TargetCounters(n) => C::TargetCounters(target_index(self.tmap, *n)),
            A::TriggerCounters(kind) => C::TriggerCounters(*kind),
            A::Those(_) => C::ThoseObjects,
            A::HostGraveyard(f) => C::HostGraveyard(f.as_ref().map(|f| self.filter(f))),
            A::DefendingGraveyard(f) => C::DefendingGraveyard(f.as_ref().map(|f| self.filter(f))),
            A::HostControllerOthers(f) => C::HostControllerOthers(self.filter(f)),
            A::Devotion { colors, .. } => C::Devotion(ColorSet::of(colors.iter().copied())),
            A::LifeGainedThisTurn { .. } => {
                C::Happened(TurnCount::of(TurnEvent::LifeGained, TurnWho::You))
            }
            A::CardTypesInGraveyard => C::CardTypesInGraveyard,
            A::SourceAllCounters { .. } => C::SourceAllCounters,
            A::SacrificedThisTurn => {
                C::Happened(TurnCount::of(TurnEvent::Sacrificed, TurnWho::You))
            }
            A::SacrificedThisTurnAnyone => {
                C::Happened(TurnCount::of(TurnEvent::Sacrificed, TurnWho::Anyone))
            }
            A::DifferentManaValues { filter, graveyard } => C::DifferentManaValues {
                filter: filter.as_ref().map(|f| self.filter(f)),
                graveyard: *graveyard,
            },
            // The triggering player's spells, as they were cast.
            A::TheyCast(f) => C::HappenedTo {
                count: TurnCount {
                    filter: Some(Box::new(self.filter(f))),
                    ..TurnCount::of(TurnEvent::Cast, TurnWho::You)
                },
                target: None,
            },
            A::TargetMilled(n) => C::HappenedTo {
                count: TurnCount::of(TurnEvent::LibraryToGraveyard, TurnWho::You),
                target: Some(target_index(self.tmap, *n)),
            },
            // "Other" than the triggering permanent, which entered under
            // your control this turn too.
            A::EnteredCount { filter, other } => {
                let n = C::Happened(TurnCount {
                    filter: Some(Box::new(self.filter(filter))),
                    ..TurnCount::of(TurnEvent::Entered, TurnWho::You)
                });
                if *other { C::Less(1, Box::new(n)) } else { n }
            }
            A::SpellsCastButFirst => C::Less(
                1,
                Box::new(C::Happened(TurnCount::of(TurnEvent::Cast, TurnWho::You))),
            ),
            A::TwoToX => C::TwoToX,
            // Every attacker declared this turn, by any player.
            A::AttackedThisTurn => C::Happened(TurnCount::of(TurnEvent::Attacked, TurnWho::Anyone)),
            A::OpponentsLostLife => {
                C::Happened(TurnCount::of(TurnEvent::LifeLost, TurnWho::Opponent))
            }
            A::CreaturesEnteredThisTurn => {
                C::Happened(TurnCount::of(TurnEvent::CreatureEntered, TurnWho::You))
            }
            A::DiscardedThisTurn | A::CycledOrDiscardedThisTurn => {
                C::Happened(TurnCount::of(TurnEvent::Discarded, TurnWho::You))
            }
            A::Tally(t) => {
                if *t == crate::ast::Tally::OpponentExcessDamaged {
                    self.pool
                        .note_history(antikythera_core::card::CardPool::HISTORY_EXCESS);
                }
                C::Happened(t.count())
            }

            A::OpponentsMoreCards | A::OpponentsMoreCardsTheir => C::OpponentsMoreCards,
            A::FewerThanTheirHand(n) => C::Minus(
                Box::new(C::Const(*n)),
                Box::new(C::Their(antikythera_core::card::PlayerCount::Hand)),
            ),
            A::OpponentsHandAtMost(n) => C::OpponentsHandAtMost(*n),
            A::Total(stat, f) => C::Total(*stat, self.filter(f)),
            A::TargetLibrary(n) => C::TargetLibrary(target_index(self.tmap, *n)),
            A::GreatestManaValueOf(f) => C::GreatestManaValueOf(self.filter(f)),
            A::GreatestManaValueInGraveyard(f) => {
                C::GreatestManaValueInGraveyard(f.as_ref().map(|f| self.filter(f)))
            }
            A::AtLeast(n, inner) => C::AtLeast(*n, Box::new(self.count_expr(inner))),
            A::ThatSpellColors => C::ThatSpellColors,
            A::SourceDamage => C::SourceDamage,
            A::TriggerAmount
            | A::ScryLooked
            | A::TriggerAmountTo { .. }
            | A::LifeYouGained
            | A::TriggerDiscarded => C::TriggerAmount,
            A::CreaturesLeftThisTurn => {
                C::Happened(TurnCount::of(TurnEvent::CreatureLeft, TurnWho::You))
            }
            A::TargetColors(n) => C::TargetColors(target_index(self.tmap, *n)),
            A::ManaSpentTarget(n) => C::TargetSpent(target_index(self.tmap, *n)),
            A::ColorsAmong(f) | A::ColorsAmongThose(f) => C::ColorsAmong(self.filter(f)),
            A::CardTypesAmong(f) => C::CardTypesAmong(self.filter(f)),
            A::CreatureTypesAmong(f) => C::CreatureTypesAmong(self.filter(f)),
            A::PlaneswalkerTypesAmong(f) => C::PlaneswalkerTypesAmong(self.filter(f)),
            A::ColorPairsAmong(f) => C::ColorPairsAmong(self.filter(f)),
            A::OpponentsControlling(f) => C::OpponentsControlling(self.filter(f)),
            A::TheirPermanents(f) | A::TheirPermanentsOpponent(f) => {
                C::TheirPermanents(self.filter(f))
            }
            A::UnlockedDoors => C::UnlockedDoors,
            A::ItsCreatureTypes(n) => C::ItsCreatureTypes(*n),
            A::Prime(c) => C::Prime(Box::new(self.count_expr(c))),
            A::CardTypesCastThisTurn => C::CardTypesCastThisTurn,
            A::CardTypesThisWay(verb) | A::CardTypesOfThe(verb) => C::CardTypesThisWay(*verb),
            A::PermanentTypesInGraveyard => C::PermanentTypesInGraveyard,
            A::GraveyardsWithAtLeast(n) => C::GraveyardsWithAtLeast(*n),
            A::CountersAmong(kind, f) => C::CountersAmong(*kind, self.filter(f)),
            A::CounterKindsAmong(f) => C::CounterKindsAmong(self.filter(f)),
            A::DifferentPowers(f) => C::DifferentPowers(self.filter(f)),
            A::SharingCreatureType(f) => C::SharingCreatureType(self.filter(f)),
            A::TriggerPtDifference => C::TriggerPtDifference,
            A::PowerOverBase => C::PowerOverBase,
            A::ChosenPowerDifference => C::ChosenPowerDifference,
            A::CoinsHeads | A::FlipsWon | A::FlipsYouWon | A::CoinHeads => C::CoinsHeads,
            A::X | A::RemovedThisWay(_) | A::Removed(_) => C::X,
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per target form
    fn target(&mut self, t: &Target) -> TargetSpec {
        match t {
            Target::Spec(s) => *s,
            Target::Filter(f) => {
                let f = self.filter(f);
                TargetSpec::Filtered(self.pool.intern_filter(f))
            }
            Target::CreatureOfSubtype(name) => {
                TargetSpec::CreatureWithSubtype(self.pool.subtype(name))
            }
            Target::Spell(f) => {
                let f = self.filter(f);
                TargetSpec::SpellFiltered(self.pool.intern_filter(f))
            }
            Target::SpellOr(f) | Target::OrSpell(f) => {
                let f = self.filter(f);
                TargetSpec::SpellOr(self.pool.intern_filter(f))
            }
            Target::PermanentOrSuspended(f) => {
                let f = self.filter(f);
                TargetSpec::PermanentOrSuspended(self.pool.intern_filter(f))
            }
            Target::PermanentOrGraveyard(f) => {
                let f = self.filter(f);
                TargetSpec::PermanentOrGraveyard(self.pool.intern_filter(f))
            }
            Target::GraveyardOrExile { grave, exile } => {
                let g = self.filter(grave);
                let e = self.filter(exile);
                TargetSpec::GraveyardOrExile {
                    grave: self.pool.intern_filter(g),
                    exile: self.pool.intern_filter(e),
                }
            }
            Target::GraveyardCard {
                filter,
                who,
                graveyards,
            } => {
                let f = self.filter(filter);
                TargetSpec::GraveyardCard {
                    filter: self.pool.intern_filter(f),
                    who: *who,
                    graveyards: *graveyards,
                }
            }
            Target::ExileCard {
                filter,
                who,
                linked,
            } => {
                let f = self.filter(filter);
                TargetSpec::ExileCard {
                    filter: self.pool.intern_filter(f),
                    who: *who,
                    linked: *linked,
                }
            }
            Target::UpTo(t) => {
                let inner = self.target(t);
                self.pool.intern_up_to(inner)
            }
            Target::Random(t) => {
                let inner = self.target(t);
                self.pool.intern_random(inner)
            }
            Target::Many {
                target,
                min,
                max,
                total,
                different,
                each_type,
                each_color,
            } => {
                let spec = self.target(target);
                // "up to X target creatures you control get +X/+X ..., where
                // X is the number of colors among permanents you control"
                // (Prismabasher): on a card without {X}, the X of its one
                // "where X is" count.
                let wheres: Vec<usize> = self
                    .card
                    .counts
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.style == crate::ast::CountStyle::Where)
                    .map(|(i, _)| i)
                    .collect();
                let x_count = match wheres.as_slice() {
                    [i] if !self
                        .card
                        .cost
                        .symbols()
                        .iter()
                        .any(|s| matches!(s, antikythera_core::mana::ManaSymbol::X)) =>
                    {
                        u8::try_from(*i).ok().map(Num::Count)
                    }
                    _ => None,
                };
                let bound = |n: Num| match (n, x_count) {
                    (Num::X, Some(c)) => c,
                    (n, _) => n,
                };
                self.pool.intern_many(antikythera_core::card::ManyTargets {
                    spec,
                    min: bound(*min),
                    // One for each card type: bounded by the types.
                    max: if *each_type || *each_color {
                        None
                    } else {
                        max.map(bound)
                    },
                    total_mv: *total,
                    different_names: *different,
                    each_card_type: *each_type,
                    each_color: *each_color,
                })
            }
        }
    }

    /// An ability's targets; its effects, compiled next, refer to a
    /// variable group as all its targets.
    fn targets(&mut self, ts: &[Target], effects: &[Sentence]) -> Vec<TargetSpec> {
        // "Whenever you attack this turn, target creature you control gets
        // +1/+1": a delayed ability's own targets, the ability's last, are
        // chosen as it triggers (CR 603.7).
        let own = effects
            .iter()
            .flat_map(|s| &s.effects)
            .find_map(|e| match e {
                Effect::Delayed {
                    own_targets: Some((start, n)),
                    ..
                } if start + n == ts.len() => Some(*start),
                _ => None,
            });
        if let Some(start) = own {
            let outer = self.targets(&ts[..start], &[]);
            let saved = self.tmap;
            let specs = ts[start..].iter().map(|t| self.target(t)).collect();
            self.tmap = saved;
            self.own_targets = Some((start, specs));
            return outer;
        }
        // (A reflexive ability's targets, `effects` empty, leave the
        // enclosing ability's.)
        if !effects.is_empty() {
            self.own_targets = None;
        }
        self.many = ts.iter().position(|t| matches!(t, Target::Many { .. }));
        // "Tap one or two target untapped creatures you control. They each
        // deal damage ... to target creature an opponent controls.": the
        // group goes last (CR 601.2c names no order among target words).
        self.tmap = TargetMap {
            group: self
                .many
                .filter(|m| m + 1 < ts.len())
                .map(|m| (m, ts.len())),
            shift: 0,
            they_target: false,
            per_opponent: false,
            that_player: None,
            spell: false,
            put_creature: false,
            kicked: None,
            delayed_about: None,
            ups: 0,
        };
        // "Any number of target enchanted creatures you control and up to
        // one other target creature you control each deal damage ...":
        // the optional targets named with the group as one subject.
        if let Some(m) = self.many {
            let u = ts[m + 1..]
                .iter()
                .take_while(|t| matches!(t, Target::UpTo(_)))
                .count();
            if u > 0 && format!("{effects:?}").contains(&format!("Targets({m}, {})", u + 1)) {
                self.tmap.group = Some((m, ts.len()));
                self.tmap.ups = u;
            }
        }
        let mut specs: Vec<TargetSpec> = ts.iter().map(|t| self.target(t)).collect();
        if let Some((m, _)) = self.tmap.group {
            let u = self.tmap.ups;
            let block: Vec<TargetSpec> = specs.drain(m..=m + u).collect();
            specs.extend_from_slice(&block[1..]);
            specs.push(block[0]);
        }
        specs
    }

    fn cost(&mut self, c: &Cost) -> CoreCost {
        CoreCost {
            craft: None,
            mana: c.mana.clone(),
            // "Remove one or more +1/+1 counters": X is at least 1.
            x_not_zero: c.x_not_zero || c.remove_one_or_more,
            uncopyable: c.uncopyable,
            discard_self: c.discard_self,
            exile_self: c.exile_self,
            bottom_self: c.bottom_self,
            own_mana: false,
            exile_hand: c.exile_hand,
            exile_this: c.exile_this,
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
            remove_among: c.remove_among.as_ref().map(|f| Box::new(self.filter(f))),
            sacrifice_any: c.sacrifice_any,
            remove_x: c.remove_x || c.remove_all,
            remove_all: c.remove_all,
            different_names: c.different_names,
            untap: c.untap,
            chosen: c.chosen,
            life: c.life,
            discard: c.discard,
            discard_x: c.discard_x,
            discard_random: c.discard_random,
            discard_filter: c.discard_filter.as_ref().map(|f| self.filter(f)),
            discard_exile: c.discard_exile,
            loyalty: c.loyalty.unwrap_or(0),
            loyalty_x: c.loyalty_x,
            loyalty_ability: c.loyalty.is_some() || c.loyalty_x,
            tap: c.tap,
            // "Sacrifice a Swamp and a Forest": every filter of the one part
            // in `sac_also`, none in `sacrifice`.
            sacrifice: match &c.sacrifice {
                None => None,
                Some(SacCost::Filter(_)) if !c.sac_also.is_empty() && !c.sac_also_part => None,
                Some(SacCost::This) => Some(CoreSacCost::This),
                Some(SacCost::Granter) => Some(CoreSacCost::Granter),
                Some(SacCost::Filter(f)) => Some(CoreSacCost::Filter(self.filter(f))),
            },
            mill: c.mill,
            exile_top: c.exile_top,
            hand_to_top: c.hand_to_top,
            bottom_this: c.bottom_this,
            sac_also: (!c.sac_also.is_empty()).then(|| {
                let first = match &c.sacrifice {
                    Some(SacCost::Filter(f)) if !c.sac_also_part => Some(self.filter(f)),
                    _ => None,
                };
                Box::new(
                    first
                        .into_iter()
                        .chain(c.sac_also.iter().map(|f| self.filter(f)))
                        .collect(),
                )
            }),
            count: c.count,
            exile_cards: c
                .exile_cards
                .as_ref()
                .filter(|g| g.pips.is_none())
                .map(|g| {
                    Box::new(antikythera_core::card::GraveExile {
                        n: g.n,
                        x: g.x,
                        filter: g.filter.as_ref().map(|f| self.filter(f)),
                        top: g.top,
                    })
                }),
            exile_pips: c.exile_cards.as_ref().and_then(|g| {
                let k = g.pips?;
                let color = *g.filter.as_ref()?.colors.as_ref()?.first()?;
                Some((color, k))
            }),
            reveal_hand: c.reveal_hand,
            reveal_self: c.reveal_this,
            behold: c.behold.as_ref().map(|b| {
                Box::new(antikythera_core::card::Behold {
                    filter: self.filter(&b.filter),
                    n: b.n,
                    exile: b.exile,
                    hand: b.reveal,
                    x: b.x,
                    strongest: b.choose,
                    warped: b.warped,
                })
            }),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per recipient
    fn recipient(
        groups: &[u16],
        many: Option<usize>,
        tmap: TargetMap,
        r: Recipient,
    ) -> CoreRecipient {
        let ti = |i: usize| target_index(tmap, i);
        match r {
            Recipient::Group(i) => CoreRecipient::Group(groups[usize::from(i)]),
            Recipient::ThoseTargetsWhere(a, i) => CoreRecipient::TargetsWhere(
                u8::try_from(ti(a)).unwrap_or(u8::MAX),
                groups[usize::from(i)],
            ),
            Recipient::GroupExceptTarget(t, i) => CoreRecipient::GroupExceptTarget(
                u8::try_from(ti(t)).unwrap_or(u8::MAX),
                groups[usize::from(i)],
            ),
            Recipient::RandomOf(i) => CoreRecipient::RandomOf(groups[usize::from(i)]),
            Recipient::RandomTarget(a, n) => CoreRecipient::RandomTarget(
                u8::try_from(ti(a)).unwrap_or(u8::MAX),
                u8::try_from(n).unwrap_or(u8::MAX),
            ),
            Recipient::ExiledWith(i) => CoreRecipient::ExiledWith(groups[usize::from(i)]),
            Recipient::Batch(i) => CoreRecipient::Batch(groups[usize::from(i)]),
            Recipient::BatchKept => CoreRecipient::BatchKept,
            Recipient::DamagedThisWay
            | Recipient::DamagedThisWayEach
            | Recipient::DamagedThisWayPlural => CoreRecipient::DamagedThisWay,
            Recipient::TriggerSpellCreatures => CoreRecipient::TriggerSpellCreatures,
            Recipient::Rest => CoreRecipient::Rest,
            Recipient::Declined(d) if d.tense == crate::ast::DeclinedTense::Does => {
                CoreRecipient::Accepted
            }
            Recipient::Declined(_) => CoreRecipient::Declined,
            Recipient::MostControl(i) => CoreRecipient::MostControl(groups[usize::from(i)]),
            Recipient::WithoutMaxSpeed => CoreRecipient::WithoutMaxSpeed,
            Recipient::OpponentsStack => CoreRecipient::OpponentsStack,
            Recipient::OtherSpells => CoreRecipient::OtherSpells,
            Recipient::StackAbilities => CoreRecipient::StackAbilities,
            Recipient::CounteredSources(i) => {
                CoreRecipient::CounteredSources(groups[usize::from(i)])
            }
            Recipient::OpponentsWithout(i) => {
                CoreRecipient::OpponentsWithout(groups[usize::from(i)])
            }
            Recipient::PlayersWhere { opponents, test } => CoreRecipient::PlayersWhere {
                opponents,
                test: match test {
                    antikythera_core::card::PlayerTest::Controls(i) => {
                        antikythera_core::card::PlayerTest::Controls(groups[usize::from(i)])
                    }
                    antikythera_core::card::PlayerTest::DidntDiscard(i) => {
                        antikythera_core::card::PlayerTest::DidntDiscard(groups[usize::from(i)])
                    }
                    t => t,
                },
            },
            Recipient::TargetAnd(t, i) => {
                CoreRecipient::TargetAndGroup(ti(t), groups[usize::from(i)])
            }
            Recipient::AttachedAnd(i) => CoreRecipient::AttachedAndSharing(groups[usize::from(i)]),
            Recipient::YouAnd(i) => CoreRecipient::YouAndGroup(groups[usize::from(i)]),
            // A variable group: its targets to the end of the list.
            // `that target 1` after "one or two target creatures": all of
            // them ("double the number of +1/+1 counters on those
            // creatures", Omnivorous Flytrap).
            Recipient::Target(i) | Recipient::ThatTarget(i) if Some(i) == many => {
                CoreRecipient::Targets(u8::try_from(ti(i)).unwrap_or(u8::MAX), u8::MAX)
            }
            Recipient::Target(i)
            | Recipient::YouAndTarget(i)
            | Recipient::SourceAndTarget(i)
            | Recipient::ThatTarget(i)
            | Recipient::OtherTarget(i)
            | Recipient::TheTarget(i)
            | Recipient::TheTargetFull(i, _)
            | Recipient::ChosenTarget(i) => CoreRecipient::Target(ti(i)),
            // "X target attacking creatures become blocked. ... deals 1
            // damage to each of those creatures": through a variable
            // group, to the end of the list.
            // "Choose target creature you own. If this spell was kicked,
            // instead choose any number of target creatures you own.
            // Return each chosen creature to your hand." (The Eagles Are
            // Coming!): either set, the group to the end of the list.
            Recipient::ThoseTargets(a, n)
            | Recipient::EachExiledThisWay(a, n, _)
            | Recipient::ThoseCards(a, n)
            | Recipient::ChosenTargets(a, n)
            | Recipient::EachChosenTargets(a, n)
                if many.is_some_and(|m| a <= m && m < a + n) =>
            {
                CoreRecipient::Targets(u8::try_from(ti(a)).unwrap_or(u8::MAX), u8::MAX)
            }
            // The group and the optional targets joined to it: one run to
            // the end of the list (`TargetMap::ups`).
            Recipient::Targets(a, n) if tmap.ups > 0 && many == Some(a) && n == tmap.ups + 1 => {
                CoreRecipient::Targets(u8::try_from(ti(a + 1)).unwrap_or(u8::MAX), u8::MAX)
            }
            // "Return up to two target creature cards ... Put a deathtouch
            // counter on either of them." (Call of the Death-Dweller): a
            // variable group among them, to the end of the list.
            Recipient::Targets(a, n) if many.is_some_and(|m| a <= m && m < a + n) => {
                CoreRecipient::Targets(u8::try_from(ti(a)).unwrap_or(u8::MAX), u8::MAX)
            }
            Recipient::Targets(a, n)
            | Recipient::ChosenTargets(a, n)
            | Recipient::EachChosenTargets(a, n)
            | Recipient::ThoseCards(a, n)
            | Recipient::EachExiledThisWay(a, n, _)
            | Recipient::ThoseTargets(a, n) => CoreRecipient::Targets(
                u8::try_from(ti(a)).unwrap_or(u8::MAX),
                u8::try_from(n).unwrap_or(u8::MAX),
            ),
            Recipient::You => CoreRecipient::You,
            Recipient::EachOpponent
            | Recipient::EachOtherPlayer
            | Recipient::EachOfYourOpponents
            | Recipient::AnOpponent
            | Recipient::AnotherPlayer => CoreRecipient::EachOpponent,
            // `SourceAnd`: split by the effects that take it
            // (`Effect::Pump`), refused elsewhere (`effect_inner`).
            Recipient::Source
            | Recipient::SourceNamed
            | Recipient::SourceCard
            | Recipient::SourceIt
            | Recipient::SourceAnd(_) => CoreRecipient::Source,
            Recipient::TriggeringCard => CoreRecipient::TriggeringCard,
            Recipient::TriggeringController { .. } | Recipient::TheTriggeringController => {
                CoreRecipient::TriggeringController
            }
            Recipient::TriggeringObject if tmap.put_creature => CoreRecipient::CreatedObject,
            Recipient::TriggeringObject
            | Recipient::TriggeringIt
            | Recipient::TheTriggeringObject
            | Recipient::TriggeringOneOfThem
            | Recipient::TriggeringOneOfOthers => CoreRecipient::TriggeringObject,
            Recipient::TriggeringThey if tmap.they_target => CoreRecipient::ControllerOf(ti(0)),
            Recipient::TriggeringPlayer if tmap.per_opponent => CoreRecipient::EachOpponent,
            Recipient::TriggeringPlayer if tmap.that_player.is_some() => {
                tmap.that_player.unwrap_or(CoreRecipient::TriggeringPlayer)
            }
            Recipient::TriggeringPlayer | Recipient::TriggeringThey => {
                CoreRecipient::TriggeringPlayer
            }
            Recipient::AttackingPlayer => CoreRecipient::AttackingPlayer,
            Recipient::DefendingPlayer | Recipient::DefendingPlayerWord => {
                CoreRecipient::DefendingPlayer
            }
            Recipient::ControllerOf(i)
            | Recipient::ThatControllerOf(i)
            | Recipient::TargetController(i)
            | Recipient::TheControllerOf(i)
            | Recipient::ThatController(i)
            | Recipient::ThatOpponent(i) => CoreRecipient::ControllerOf(ti(i)),
            Recipient::OwnerOf(i) | Recipient::ThatOwner(i) => CoreRecipient::OwnerOf(ti(i)),
            Recipient::SourceOwner => CoreRecipient::SourceOwner,
            Recipient::EachCreature => CoreRecipient::EachCreature,
            Recipient::EachPlayer => CoreRecipient::EachPlayer,
            Recipient::EachCreatureYouControl => CoreRecipient::EachCreatureYouControl,
            Recipient::EachPermanentYouControl => CoreRecipient::EachPermanentYouControl,
            Recipient::SameObject
            | Recipient::SameCard
            | Recipient::SameThat
            | Recipient::SameToken
            | Recipient::SameTheToken
            | Recipient::SameTokens
            | Recipient::SameLands
            | Recipient::SameCards
            | Recipient::SameExiledCards
            | Recipient::SameExiledCard
            | Recipient::SameCreatures
            | Recipient::SameThem => CoreRecipient::SameObject,
            Recipient::CreatedTokens
            | Recipient::CreatedThem
            | Recipient::CreatedThose
            | Recipient::CreatedCreatures => CoreRecipient::CreatedTokens,
            Recipient::PutLands => CoreRecipient::PutOntoBattlefieldThisWay,
            Recipient::TappedToPay => CoreRecipient::TappedThisWay,
            // `ChosenOf`: chosen by the `ChooseAct` compiled before the
            // effect.
            // Chosen first (`Compiler::effect`), then "it".
            // `ChosenOne`: by an `Effect::PlayerChooses` just before.
            Recipient::OneExiledWith(..)
            | Recipient::RandomExiledWith(_)
            | Recipient::ChosenOf(_)
            | Recipient::ChosenOne(_)
            | Recipient::Manifested
            | Recipient::CreatedObject
            | Recipient::CreatedThat
            | Recipient::CreatedThatToken
            | Recipient::CreatedThatLand
            | Recipient::CreatedThatCard
            | Recipient::CreatedThatNonland
            | Recipient::CreatedIt
            | Recipient::CreatedExiledCard
            | Recipient::Blighted => CoreRecipient::CreatedObject,
            Recipient::Attached => CoreRecipient::Attached,
            Recipient::AttachedController => CoreRecipient::AttachedController,
            Recipient::AttachedOwner => CoreRecipient::AttachedOwner,
            Recipient::ChosenPlayer => CoreRecipient::ChosenPlayer,
            Recipient::ChosenLinked => CoreRecipient::ChosenLinked,
            Recipient::BlockingIt => CoreRecipient::BlockingIt,
            Recipient::Convoked => CoreRecipient::Convoked,
            Recipient::ExiledCard | Recipient::ExiledCards | Recipient::ACardExiledWith => {
                CoreRecipient::ExiledCard
            }
            Recipient::ExiledCardOwner => CoreRecipient::ExiledCardOwner,
            Recipient::Granter | Recipient::GranterIt => CoreRecipient::Granter,
            Recipient::GranterController => CoreRecipient::GranterController,
            Recipient::SourceController => CoreRecipient::SourceController,
            Recipient::OthersThanTriggeringPlayer | Recipient::TriggeringPlayersOpponents => {
                CoreRecipient::OthersThanTriggeringPlayer
            }
            Recipient::Those(crate::ast::Those::Spells) => CoreRecipient::ThoseSpells,
            Recipient::Those(crate::ast::Those::Exiled | crate::ast::Those::ExiledAll) => {
                CoreRecipient::ExiledThisWay
            }
            Recipient::Those(_) | Recipient::TheChosenCreatures => CoreRecipient::ThoseObjects,
        }
    }

    /// What an `instead` sentence checks, as it resolves.
    fn instead_cond(&mut self, cond: &InsteadCond) -> EffectCond {
        match cond {
            InsteadCond::Kicked | InsteadCond::KickedIt => EffectCond::Kicked,
            InsteadCond::Static(c) => {
                let c = self.static_cond(c);
                EffectCond::Static(self.pool.intern_condition(c))
            }
            InsteadCond::Target { n, filter, .. } => EffectCond::Target {
                n: u8::try_from(*n).unwrap_or(u8::MAX),
                filter: Box::new(self.filter(filter)),
            },
            InsteadCond::ThisWay(c) => EffectCond::ThisWay(self.this_way_cond(c)),
            // "If that land is a Mountain, ... instead": the triggering
            // object (CR 608.2h).
            InsteadCond::It { filter, .. } => EffectCond::Target {
                n: antikythera_core::card::IF_TRIGGER_OBJ,
                filter: Box::new(self.filter(filter)),
            },
        }
    }

    #[allow(clippy::too_many_lines)]
    fn sentences(&mut self, ss: &[Sentence]) -> Result<Vec<CoreEffect>, CompileError> {
        let moved;
        let ss = match delayed_return_rider(ss) {
            Some(v) => {
                moved = v;
                moved.as_slice()
            }
            None => ss,
        };
        let mut out: Vec<CoreEffect> = Vec::new();
        // Where the previous sentence's effects start, and that sentence.
        let mut prev: Option<(usize, &Sentence)> = None;
        for s in ss {
            // "Create three ... tokens. If this spell's sneak cost was
            // paid, they enter tapped and attacking." (CR 508.4): the
            // creation, tapped and attacking instead while the condition
            // holds.
            if let [Effect::IfCondition(c, inner, _)] = s.effects.as_slice()
                && let [Sentence { effects: e, .. }] = inner.as_slice()
                && matches!(e.as_slice(), [Effect::EnterTappedAttacking])
            {
                let Some((start, _)) = prev.take() else {
                    return self.err("`they enter tapped and attacking` follows a sentence");
                };
                let base = out.split_off(start);
                let mut alt = Vec::with_capacity(base.len() + 1);
                for e in &base {
                    let mut e = e.clone();
                    if let CoreEffect::CreateToken { tapped, .. } = &mut e {
                        *tapped = true;
                    }
                    alt.push(e);
                }
                if !base
                    .iter()
                    .any(|e| matches!(e, CoreEffect::CreateToken { .. }))
                {
                    return self.err(
                        "`they enter tapped and attacking` follows a sentence creating tokens",
                    );
                }
                alt.push(CoreEffect::CreatedAttack);
                let c = self.static_cond(c);
                let cond = EffectCond::Static(self.pool.intern_condition(c));
                out.push(CoreEffect::Instead { cond, base, alt });
                continue;
            }
            if let [
                Effect::Instead {
                    cond,
                    effects,
                    label: instead_label,
                    ..
                },
            ] = s.effects.as_slice()
            {
                // CR 608.2c: the sentence before happens unless the
                // condition holds; these happen instead.
                let Some((start, before)) = prev.take() else {
                    return self.err("an `instead` sentence needs a sentence before it");
                };
                // `delayed this: <effects> when next ...; if kicked, ...
                // instead`: the `instead` would replace creating the delayed
                // trigger, not its effects. Written inside it (`delayed
                // this: <effects>; if kicked, ... instead when next ...`) it
                // means what it prints.
                if matches!(before.effects.last(), Some(Effect::Delayed { .. }))
                    && !effects.iter().any(|s| {
                        s.effects
                            .iter()
                            .any(|e| matches!(e, Effect::Delayed { .. }))
                    })
                {
                    return self.err(
                        "an `instead` after a delayed trigger: put it inside the delayed trigger, before `when`",
                    );
                }
                // "Adamant — If at least three green mana was spent to cast
                // this spell, instead return those cards to your hand and
                // exile Once and Future.": an ability word's paragraph
                // naming all the targets ("those cards") replaces the
                // whole spell before it, not only its last sentence (CR
                // 608.2c).
                let start = if (instead_label.is_some() || s.label.is_some())
                    && effects.iter().any(|s| {
                        s.effects
                            .iter()
                            .map(|e| format!("{e:?}"))
                            .any(|d| d.contains("ThoseCards(0, ") || d.contains("ThoseTargets(0, "))
                    }) {
                    0
                } else {
                    start
                };
                let base = out.split_off(start);
                // A kicked spell's own targets replace the others (CR
                // 601.2c): numbered from 0 among the kicked spell's.
                let drops = matches!(
                    s.effects.as_slice(),
                    [Effect::Instead {
                        cond: crate::ast::InsteadCond::Kicked
                            | crate::ast::InsteadCond::Static(crate::ast::StaticCond::Teamwork),
                        ..
                    }]
                )
                .then_some(self.card.kicked_drops)
                .flatten();
                let outer = self.tmap.shift;
                if let Some(n) = drops {
                    self.tmap.shift = n;
                }
                let alt = self.sentences(&same_damage_recipients(effects, before));
                self.tmap.shift = outer;
                let mut alt = alt?;
                // "... becomes an artifact creature with base power and
                // toughness 4/3. If evidence was collected, it has base
                // power and toughness 1/1 until end of turn instead.": the
                // later text modifies only the P/T of the earlier
                // instruction (CR 608.2c), so it still becomes one.
                if let (
                    [CoreEffect::Animate { pt: Some(_), .. }],
                    [
                        CoreEffect::SetBasePt {
                            power, toughness, ..
                        },
                    ],
                ) = (base.as_slice(), alt.as_slice())
                {
                    let mut modified = base[0].clone();
                    if let CoreEffect::Animate { pt, .. } = &mut modified {
                        *pt = Some((*power, *toughness));
                    }
                    alt = vec![modified];
                }
                instead_reads_base(&base, &mut alt);
                let cond = self.instead_cond(cond);
                out.push(CoreEffect::Instead { cond, base, alt });
                continue;
            }
            // "Until the end of your next turn, whenever ...": a delayed
            // trigger's duration only (no continuous effect has it).
            // "gain control of that creature until the end of your next
            // turn" (Evil's Thrall): control only.
            let control_only = !s.eot_first
                && s.effects
                    .iter()
                    .all(|e| matches!(e, Effect::GainControl { forever: false, .. }));
            if s.lasting == Some(antikythera_core::card::Lasting::EndOfYourNextTurn)
                && !matches!(
                    s.effects.as_slice(),
                    [Effect::Delayed {
                        this_turn: true,
                        ..
                    }]
                )
                && !control_only
                // "Until the end of your next turn, they can't phase in."
                && !matches!(s.effects.as_slice(), [Effect::NoPhaseIn { .. }])
            {
                return self.err(
                    "`until the end of your next turn` takes only a `whenever` delayed trigger or `gain control of ...`",
                );
            }
            let start = out.len();
            // "For each opponent, exile up to one target creature that
            // player controls and that player gains life equal to its
            // power." (Luminate Primordial): "that player" is the opponent.
            let outer_per_opponent =
                std::mem::replace(&mut self.tmap.per_opponent, s.per_opponent && !s.per_player);
            for (i, e) in s.effects.iter().enumerate() {
                // "exile it at end of combat, then return it to the
                // battlefield transformed under your control" (Conqueror's
                // Galleon): the clauses after a delayed trigger written
                // effects first, joined by "then", are the delayed
                // trigger's too.
                if let Effect::Delayed {
                    effects: body,
                    trigger_first: false,
                    closed: false,
                    ..
                } = e
                    && i + 1 < s.effects.len()
                    && matches!(
                        s.joins.get(i),
                        Some(crate::ast::Join::Then | crate::ast::Join::ThenRepeat)
                    )
                    && let Some(last) = body.last()
                {
                    let mut last = last.clone();
                    last.effects.extend(s.effects[i + 1..].iter().cloned());
                    last.joins.extend(s.joins[i..].iter().copied());
                    let mut body = body.clone();
                    *body.last_mut().expect("a last sentence") = last;
                    let mut e = e.clone();
                    if let Effect::Delayed { effects, .. } = &mut e {
                        *effects = body;
                    }
                    self.effect(&e, &mut out)?;
                    break;
                }
                // "For each {R}{R} spent to cast it, it gets +1/+0 and gains
                // trample and haste until end of turn." (Bladecoil
                // Serpent): the grant after a pump led by `count foreach`
                // happens as many times as the pump, none for 0.
                if i > 0
                    && let Effect::Grant { to, .. } = e
                    && let Some(Effect::PumpVar {
                        times: times @ Num::Count(c),
                        to: pumped,
                        ..
                    }) = s.effects.first()
                    && pumped == to
                    && self
                        .card
                        .counts
                        .get(usize::from(*c))
                        .is_some_and(|c| c.style == crate::ast::CountStyle::ForEach)
                {
                    let at = out.len();
                    self.effect(e, &mut out)?;
                    let effects = out.split_off(at);
                    out.push(CoreEffect::Repeat {
                        extra: *times,
                        effects,
                        exact: true,
                    });
                    continue;
                }
                self.effect(e, &mut out)?;
                // "Enchanted permanent's controller sacrifices a nonland
                // permanent of their choice, then that player loses 1
                // life." (Strangling Grasp): the player who sacrificed.
                if let Some(CoreEffect::SacrificeChosen { who, .. }) = out.last()
                    && matches!(
                        who,
                        CoreRecipient::AttachedController | CoreRecipient::ControllerOf(_)
                    )
                {
                    self.tmap.that_player = Some(*who);
                }
            }
            self.tmap.that_player = None;
            self.tmap.per_opponent = outer_per_opponent;
            // "Each player reveals the top card of their library, loses
            // life equal to that card's mana value, then puts it into
            // their hand." (Duskmantle Seer): each player does the whole
            // sentence in turn, "that card" their own.
            if let [
                CoreEffect::RevealTop {
                    who: CoreRecipient::EachPlayer,
                    look: false,
                },
                CoreEffect::LoseLife {
                    who: CoreRecipient::EachPlayer,
                    ..
                },
                CoreEffect::PutCard { .. },
            ] = &out[start.min(out.len())..]
            {
                let mut each = out.split_off(start);
                for e in &mut each {
                    if let CoreEffect::RevealTop { who, .. } | CoreEffect::LoseLife { who, .. } = e
                    {
                        *who = CoreRecipient::You;
                    }
                }
                out.push(CoreEffect::PlayerDoes {
                    who: CoreRecipient::EachPlayer,
                    effects: each,
                });
            }
            // CR 611.2b: "... until your next turn", "... for as long as
            // this creature remains on the battlefield".
            if let Some(lasting) = s.lasting {
                let effects = out.split_off(start);
                out.push(CoreEffect::Lasting { lasting, effects });
            }
            if self.tmap.spell
                && s.effects
                    .iter()
                    .any(|e| matches!(e, Effect::PutFromHand { .. }))
            {
                self.tmap.put_creature = true;
            }
            // "If the exiled card is a land card, repeat this process.":
            // a condition holding `repeat this process` makes everything up
            // to it in the ability the process (the marker at the top of a
            // list is the condition's own).
            // (A sentence may fold the one before into its own effect.)
            if out[start.min(out.len().saturating_sub(1))..]
                .iter()
                .any(|e| {
                    !matches!(e, CoreEffect::RepeatProcessAgain { .. })
                        && e.with_nested()
                            .iter()
                            .any(|n| matches!(n, CoreEffect::RepeatProcessAgain { .. }))
                })
            {
                let effects = std::mem::take(&mut out);
                out.push(CoreEffect::RepeatProcessWhile(effects));
            }
            prev = Some((start, s));
        }
        Ok(out)
    }

    fn this_way_cond(
        &mut self,
        c: &crate::ast::ThisWayCond,
    ) -> antikythera_core::card::ThisWayCond {
        antikythera_core::card::ThisWayCond {
            verb: c.verb,
            filter: c.filter.as_ref().map(|f| Box::new(self.filter(f))),
            negated: c.negated,
            by_you: matches!(
                c.wording,
                crate::ast::ThisWayWording::You
                    | crate::ast::ThisWayWording::YouNow
                    | crate::ast::ThisWayWording::Returned
                    | crate::ast::ThisWayWording::ReturnedNow
                    | crate::ast::ThisWayWording::Drew
                    | crate::ast::ThisWayWording::DrewAtLeast(_)
                    | crate::ast::ThisWayWording::YouAtLeast { .. }
            ),
            at_least: match c.wording {
                crate::ast::ThisWayWording::YouAtLeast { n, .. }
                | crate::ast::ThisWayWording::DrewAtLeast(n) => n,
                _ => 0,
            },
            shared_type: matches!(
                c.wording,
                crate::ast::ThisWayWording::TwoShareType
                    | crate::ast::ThisWayWording::TwoShareTypeAre
            ),
            shared_color: c.wording == crate::ast::ThisWayWording::TwoShareColor,
        }
    }

    fn choice_kind(&mut self, k: &ChoiceKind) -> CoreChoiceKind {
        match k {
            ChoiceKind::Color { except } => CoreChoiceKind::Color { except: *except },
            ChoiceKind::Colors => CoreChoiceKind::Colors,
            ChoiceKind::CreatureType { except } => CoreChoiceKind::CreatureType {
                except: except.as_ref().map(|s| self.pool.subtype(s)),
            },
            ChoiceKind::LandType(lands) => {
                CoreChoiceKind::LandType(ColorSet::of(lands.iter().copied()))
            }
            ChoiceKind::Named(names) => {
                CoreChoiceKind::Named(u8::try_from(names.len()).unwrap_or(u8::MAX))
            }
            ChoiceKind::CardName { nonland, look } => CoreChoiceKind::CardName {
                nonland: *nonland,
                look: *look,
            },
            ChoiceKind::CardNameOf(k) => CoreChoiceKind::CardNameOf(*k),
            ChoiceKind::Parity => CoreChoiceKind::Parity,
            ChoiceKind::CreatureTypeIn(names) => {
                let mut types = [antikythera_core::card::Subtype::default(); 8];
                for (t, n) in types.iter_mut().zip(names) {
                    *t = self.pool.subtype(n);
                }
                CoreChoiceKind::CreatureTypeIn {
                    types,
                    len: u8::try_from(names.len().min(8)).unwrap_or(8),
                }
            }
            ChoiceKind::Number { min, max } => CoreChoiceKind::Number {
                min: *min,
                max: *max,
            },
            ChoiceKind::CardType { except, look, only } => CoreChoiceKind::CardType {
                except: *except,
                look: *look,
                only: antikythera_core::card::TypeSet::of(only.iter().copied()),
            },
            ChoiceKind::Player { opponent } => CoreChoiceKind::Player {
                opponent: *opponent,
            },
            ChoiceKind::OtherCreatureYouControl => CoreChoiceKind::OtherCreatureYouControl,
            ChoiceKind::CreatureYouControlAttach => CoreChoiceKind::CreatureYouControlAttach,
        }
    }

    /// An effect; one on "all enchantments of the color of your choice"
    /// asks first (CR 608.2d), unless the resolution already chose.
    #[allow(clippy::too_many_lines)] // the rewrites around one effect
    fn effect(&mut self, e: &Effect, out: &mut Vec<CoreEffect>) -> Result<(), CompileError> {
        self.implied_used.set(None);
        // "Then repeat this process X more times.": everything before it
        // in the ability (CR 608.2c).
        if let Effect::Repeat(n) = e {
            let effects = std::mem::take(out);
            out.push(CoreEffect::Repeat {
                extra: *n,
                effects,
                exact: false,
            });
            return Ok(());
        }
        // "Return a creature card exiled with this land to the
        // battlefield": the card is chosen from the pile first (CR 607.2a,
        // 608.2d), then the effect acts on it.
        if let Some((i, random)) = one_exiled_with(e) {
            let Some(f) = self.card.groups.get(usize::from(i)) else {
                return self.err("`1 card exiled with this` names no filter");
            };
            let filter = self.filter(f);
            // The choice among the exiled cards judges the filter's
            // characteristics only (w28-rules-04b).
            if filter.mana_value.is_some() {
                return self.err(
                    "`1 ... exiled with this`: a mana value in the filter isn't judged there",
                );
            }
            out.push(CoreEffect::ChooseAct {
                act: if random {
                    antikythera_core::card::ChooseAct::ExiledWithRandom
                } else {
                    antikythera_core::card::ChooseAct::ExiledWith
                },
                filter,
                count: antikythera_core::card::Num::N(1),
                up_to: false,
            });
        }
        let start = out.len();
        self.effect_inner(e, out)?;
        // "When this Aura enters, tap enchanted creature and put X sleep
        // counters on it.": `it` is the creature just tapped, not the
        // Aura that triggered.
        if let Effect::AddCounters {
            to: Recipient::TriggeringIt,
            ..
        } = e
            && matches!(
                out[..start].last(),
                Some(CoreEffect::Tap {
                    to: CoreRecipient::Attached
                })
            )
        {
            for c in &mut out[start..] {
                if let CoreEffect::AddCounters { to, .. } = c {
                    *to = CoreRecipient::Attached;
                }
            }
        }
        // "Exile this creature, then return it to the battlefield tapped"
        // (Ojutai Exemplars): `it` is the card just exiled, not what
        // triggered the ability.
        if let Effect::ReturnToBattlefield {
            what: Recipient::TriggeringIt,
            ..
        } = e
            && matches!(
                out[..start].last(),
                Some(CoreEffect::Exile {
                    what: CoreRecipient::Source
                })
            )
        {
            for c in &mut out[start..] {
                if let CoreEffect::ReturnToBattlefield { what, .. } = c {
                    *what = CoreRecipient::Source;
                }
            }
        }
        // "Choose a creature or planeswalker, then destroy all other
        // creatures and planeswalkers." (Deadly Vanity): "other" is other
        // than the chosen one, the permanents not chosen.
        if let (
            Some(CoreEffect::ChooseAct {
                act: antikythera_core::card::ChooseAct::Choose,
                filter: chosen,
                ..
            }),
            [
                CoreEffect::Destroy {
                    to: CoreRecipient::Group(g),
                },
            ],
        ) = (out[..start].last(), &out[start..])
        {
            let group = self.pool.filter(*g);
            if group.relation == antikythera_core::card::Relation::Other
                && (ObjFilter {
                    relation: antikythera_core::card::Relation::Any,
                    ..group.clone()
                }) == *chosen
            {
                out[start] = CoreEffect::Destroy {
                    to: CoreRecipient::Rest,
                };
            }
        }
        // "you may put a creature card from your hand onto the battlefield
        // and attach this Equipment to it" (Deathrender): `it` is the
        // card just put onto the battlefield.
        if let Effect::Attach {
            to: Recipient::TriggeringIt,
            ..
        } = e
            && matches!(out[..start].last(), Some(CoreEffect::PutFromHand { .. }))
        {
            for c in &mut out[start..] {
                if let CoreEffect::Attach { to, .. } = c {
                    *to = CoreRecipient::CreatedObject;
                }
            }
        }
        // "Tap up to two target creatures. Put a stun counter on each of
        // them.": with no tokens created before it, "them" is what the
        // effect before acted on.
        if let Effect::AddCounters {
            to: Recipient::CreatedThem,
            ..
        } = e
            && !self.created_tokens
            && !out[..start].iter().any(|c| {
                matches!(
                    c,
                    CoreEffect::CreateToken { .. }
                        | CoreEffect::CreateTokenCopy { .. }
                        | CoreEffect::Amass { .. }
                )
            })
        {
            // One instruction per target, as the tap was compiled.
            let mut before: Vec<CoreRecipient> = out[..start]
                .iter()
                .rev()
                .map_while(|c| match c {
                    // "Return up to three target creature cards ... to the
                    // battlefield. Put a +1/+1 counter on each of them."
                    // (the targets found where they went, CR 400.7).
                    CoreEffect::Tap { to }
                    | CoreEffect::Pump { to, .. }
                    | CoreEffect::ReturnToBattlefield {
                        what: to @ CoreRecipient::Targets(..),
                        ..
                    } => Some(*to),
                    _ => None,
                })
                .collect();
            before.reverse();
            if before.is_empty()
                && let Some(r) = self.chose_target
            {
                before.push(Self::recipient(&self.groups, self.many, self.tmap, r));
            }
            if before.is_empty() {
                return self
                    .err("`each of them` needs tokens created, or a tap or pump, before it");
            }
            let put = out.split_off(start);
            for to in before {
                for c in &put {
                    let mut c = c.clone();
                    if let CoreEffect::AddCounters { to: t, .. } = &mut c {
                        *t = to;
                    }
                    out.push(c);
                }
            }
        }
        if out[start..].iter().any(|c| {
            matches!(
                c,
                CoreEffect::CreateToken { .. }
                    | CoreEffect::CreateTokenCopy { .. }
                    | CoreEffect::Amass { .. }
            )
        }) {
            self.created_tokens = true;
        }
        if let Some(k) = self.implied_used.take()
            && !out[..start]
                .iter()
                .any(|e| matches!(e, CoreEffect::Choose(_)))
        {
            out.insert(start, CoreEffect::Choose(k));
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn effect_inner(&mut self, e: &Effect, out: &mut Vec<CoreEffect>) -> Result<(), CompileError> {
        let groups = self.groups.clone();
        let many = self.many;
        let tmap = self.tmap;
        let implied = self.implied.clone();
        let used = std::rc::Rc::clone(&self.implied_used);
        // A pair subject ("you and target opponent", "this creature and
        // up to one other target creature") only where an arm below splits
        // it into one effect for each.
        let pair = std::cell::Cell::new(false);
        let r = |x: Recipient| {
            if let Recipient::Group(i) = x
                && let Some(Some(k)) = implied.get(usize::from(i))
            {
                used.set(Some(*k));
            }
            if matches!(
                x,
                Recipient::YouAndTarget(_)
                    | Recipient::SourceAndTarget(_)
                    | Recipient::SourceAnd(_)
            ) {
                pair.set(true);
            }
            Self::recipient(&groups, many, tmap, x)
        };
        let result = self.effect_match(e, out, &r);
        if pair.get() {
            return self.err(
                "`you and target ...` and `this and target ...` as a subject only of `draw`, `gets` and `create`",
            );
        }
        result
    }

    #[allow(clippy::too_many_lines)]
    fn effect_match(
        &mut self,
        e: &Effect,
        out: &mut Vec<CoreEffect>,
        r: &dyn Fn(Recipient) -> CoreRecipient,
    ) -> Result<(), CompileError> {
        match e {
            Effect::DealDamage { to, .. } if to.is_empty() => {
                return self.err("`deal N damage` without `to` only in an `instead` sentence");
            }
            // "it deals 1 damage to each opponent" about the triggering
            // creature: that creature is the source (CR 120.3).
            Effect::DealDamage {
                amount,
                to,
                by:
                    by @ (Recipient::TriggeringIt
                    | Recipient::TriggeringObject
                    | Recipient::Attached
                    | Recipient::Granter
                    | Recipient::GranterIt
                    | Recipient::Target(_)
                    | Recipient::ThatTarget(_)
                    | Recipient::EachCreatureYouControl
                    | Recipient::Group(_)
                    | Recipient::SameObject),
                ..
            } => {
                for t in to {
                    out.push(CoreEffect::DamageFrom {
                        source: r(*by),
                        amount: *amount,
                        to: r(*t),
                    });
                }
            }
            Effect::DealDamage { amount, to, .. } => {
                // "deal 2 damage to another creature you control": the
                // controller chooses one as it resolves (CR 608.2d).
                if let [Recipient::ChosenOne(i)] = to.as_slice() {
                    let f = self.card.groups[usize::from(*i)].clone();
                    let filter = self.filter(&f);
                    out.push(CoreEffect::PlayerChooses {
                        who: CoreRecipient::You,
                        filter,
                    });
                }
                for t in to {
                    out.push(CoreEffect::DealDamage {
                        amount: *amount,
                        to: r(*t),
                    });
                }
            }
            // "This creature and up to one other target creature each get
            // +3/+3 until end of turn": the source, then the target (if
            // one was chosen).
            // "This creature and each other creature with the same name
            // as it get +3/+3 until end of turn" (Cylian Sunsinger): the
            // source, then the others.
            Effect::Pump {
                power,
                toughness,
                to: Recipient::SourceAnd(g),
            } => {
                for to in [CoreRecipient::Source, r(Recipient::Group(*g))] {
                    out.push(CoreEffect::Pump {
                        power: *power,
                        toughness: *toughness,
                        to,
                    });
                }
            }
            Effect::Pump {
                power,
                toughness,
                to: Recipient::SourceAndTarget(a),
            } => {
                for to in [CoreRecipient::Source, r(Recipient::Target(*a))] {
                    out.push(CoreEffect::Pump {
                        power: *power,
                        toughness: *toughness,
                        to,
                    });
                }
            }
            Effect::Pump {
                power,
                toughness,
                to,
            } => out.push(CoreEffect::Pump {
                power: *power,
                toughness: *toughness,
                to: r(*to),
            }),
            Effect::Destroy { to, no_regen, .. } => {
                // One destruction of all of them (CR 608.2): a group
                // judged by what it's attached to ("all permanents
                // attached to creatures") goes first, before destroying the
                // hosts would unattach it.
                let attached_to_host = |t: &Recipient| {
                    matches!(t, Recipient::Group(i) if self.card.groups.get(usize::from(*i))
                        .is_some_and(|f| f.status.on.is_some()))
                };
                let mut to = to.clone();
                to.sort_by_key(|t| !attached_to_host(t));
                for t in &to {
                    out.push(if *no_regen {
                        CoreEffect::DestroyNoRegen { to: r(*t) }
                    } else {
                        CoreEffect::Destroy { to: r(*t) }
                    });
                }
            }
            Effect::GainLife { amount, who } => {
                self.they_control_for_target(*amount, *who)?;
                out.push(CoreEffect::GainLife {
                    amount: *amount,
                    who: r(*who),
                });
            }
            // "Each player loses 1 life for each creature they control"
            // (two players: you, then your opponent).
            Effect::LoseLife {
                amount: Num::Count(i),
                who: Recipient::EachPlayer,
            } if let Some(&(_, twin)) = self.they_twins.iter().find(|(a, _)| a == i) => {
                out.push(CoreEffect::LoseLife {
                    amount: Num::Count(twin),
                    who: CoreRecipient::You,
                });
                out.push(CoreEffect::LoseLife {
                    amount: Num::Count(*i),
                    who: CoreRecipient::EachOpponent,
                });
            }
            Effect::LoseLife { amount, who } => {
                self.they_control_for_target(*amount, *who)?;
                out.push(CoreEffect::LoseLife {
                    amount: *amount,
                    who: r(*who),
                });
            }
            Effect::LoseHalfLife { who } => out.push(CoreEffect::LoseHalfLife { who: r(*who) }),
            Effect::GroupDamagesOwn {
                by,
                amount,
                attached,
            } => out.push(CoreEffect::DamageFromEachToOwn {
                source: r(*by),
                amount: *amount,
                attached: *attached,
            }),
            Effect::LoseGame { who } => out.push(CoreEffect::LoseGame { who: r(*who) }),
            // "You and target opponent each draw a card": you, then the
            // target.
            Effect::DrawCards {
                count,
                who: Some(Recipient::YouAndTarget(a)),
            } => {
                for who in [CoreRecipient::You, r(Recipient::Target(*a))] {
                    out.push(CoreEffect::DrawCards { count: *count, who });
                }
            }
            Effect::DrawCards { count, who } => out.push(CoreEffect::DrawCards {
                count: *count,
                who: who.map_or(CoreRecipient::You, r),
            }),
            Effect::Mill { count, who } => out.push(CoreEffect::Mill {
                count: *count,
                who: who.map_or(CoreRecipient::You, r),
            }),
            Effect::AddCountersCapped {
                kind,
                count,
                to,
                cap,
            } => out.push(CoreEffect::AddCountersCapped {
                kind: *kind,
                count: *count,
                to: r(*to),
                cap: *cap,
            }),
            Effect::AddCounters { kind, count, to } => out.push(CoreEffect::AddCounters {
                kind: *kind,
                count: *count,
                to: r(*to),
            }),
            Effect::AddCountersOneOf {
                kind, count, of, ..
            } => {
                out.push(CoreEffect::AddCountersOneOf {
                    kind: *kind,
                    count: *count,
                    of: r(*of),
                });
            }
            // One instruction per kind, in printed order (CR 122.6: each is
            // its own event).
            Effect::AddCounterList { counters, to } => {
                for (kind, count) in counters {
                    out.push(CoreEffect::AddCounters {
                        kind: *kind,
                        count: *count,
                        to: r(*to),
                    });
                }
            }
            Effect::DealDamageEvenly { amount, to } => {
                out.push(CoreEffect::DealDamageEvenly {
                    amount: *amount,
                    to: r(*to),
                });
            }
            Effect::DealDamageDivided { amount, to } => {
                out.push(CoreEffect::DealDamageDivided {
                    amount: *amount,
                    to: r(*to),
                });
            }
            // CR 608.2d: divided as it resolves, a counter at a time on a
            // permanent the controller chooses.
            Effect::DistributeCountersChosen {
                kind,
                count,
                filter,
            } => {
                let filter = self.filter(filter);
                // "among any number of creatures and/or Vehicles target
                // player controls" (Invoke Justice): that player's.
                // (`andor creature or Vehicle target player controls`: on
                // the last alternative.)
                let that = filter
                    .that_player
                    .or_else(|| filter.or.as_ref().and_then(|o| o.that_player));
                let who = match that {
                    Some(antikythera_core::card::ThatPlayer::Target(n)) => {
                        Some(CoreRecipient::Target(usize::from(n)))
                    }
                    _ => None,
                };
                let (times, repeat) = match count {
                    Num::N(n) => (*n, None),
                    // A count: a counter at a time, that many times
                    // (evaluated once, as the effect begins).
                    other => (1, Some(*other)),
                };
                let start = out.len();
                for _ in 0..times {
                    // Among every permanent matching (anyone's unless the
                    // filter names a controller).
                    out.push(CoreEffect::ChooseFor(Box::new(
                        antikythera_core::card::ChooseFor {
                            who,
                            by_you: true,
                            slots: vec![antikythera_core::card::ChooseSlot {
                                filter: filter.clone(),
                                count: 1,
                            }],
                            among: None,
                            up_to: false,
                            total_power: None,
                            starting_with_you: false,
                        },
                    )));
                    out.push(CoreEffect::AddCounters {
                        kind: *kind,
                        count: Num::N(1),
                        to: CoreRecipient::CreatedObject,
                    });
                }
                if let Some(extra) = repeat {
                    let effects = out.split_off(start);
                    out.push(CoreEffect::Repeat {
                        extra,
                        effects,
                        exact: true,
                    });
                }
            }
            Effect::DistributeCounters { kind, count, to } => {
                out.push(CoreEffect::DistributeCounters {
                    kind: *kind,
                    count: *count,
                    to: r(*to),
                });
            }
            Effect::RemoveCounters { kind, count, to } => out.push(CoreEffect::RemoveCounters {
                kind: *kind,
                count: *count,
                to: r(*to),
            }),
            Effect::RemoveAllWorded { kind, to, .. } => out.push(CoreEffect::RemoveCounters {
                kind: *kind,
                count: Num::N(antikythera_core::card::REMOVE_ALL),
                to: r(*to),
            }),
            Effect::ChosenCounterKind { kinds, to } => {
                out.push(CoreEffect::ChosenCounterKind {
                    kinds: kinds.clone(),
                    to: r(*to),
                });
            }
            Effect::RandomCounterKind { kinds, to } => {
                out.push(CoreEffect::RandomCounterKind {
                    kinds: kinds.clone(),
                    to: r(*to),
                });
            }
            Effect::AddOrRemoveEachKind { to } => {
                out.push(CoreEffect::AddOrRemoveEachKind { to: r(*to) });
            }
            Effect::AddCounterChosen { to, .. } => {
                out.push(CoreEffect::AddCounterChosen { to: r(*to) });
            }
            Effect::TriggerAgainWhileTapped { to } => {
                out.push(CoreEffect::TriggerAgainWhileTapped { to: r(*to) });
            }
            Effect::RemoveCounterChosen {
                to,
                up_to,
                up_to_x,
                kind,
            } => {
                out.push(CoreEffect::RemoveCounterChosen {
                    to: r(*to),
                    up_to: *up_to,
                    up_to_x: *up_to_x,
                    kind: *kind,
                });
            }
            Effect::KeywordCountersFrom { from, kinds } => {
                out.push(CoreEffect::KeywordCountersFrom {
                    from: r(*from),
                    kinds: kinds.clone(),
                });
            }
            Effect::RemoveAllCounters { to } => {
                out.push(CoreEffect::RemoveAllCounters { to: r(*to) });
            }
            Effect::ReturnToHand { what, .. } => {
                for w in what {
                    out.push(CoreEffect::ReturnToHand { what: r(*w) });
                }
            }
            Effect::ReturnToBattlefield {
                what,
                counters,
                tapped,
                under_you,
                under_opponent,
                attached,
                put: _,
                attacking,
                additional: _,
                more,
                if_creature,
                if_creature_late: _,
                if_creature_way: _,
                transformed,
                owners: _,
                front_up: _,
                first: _,
                enters_attacking: _,
                no_zone: _,
            } => {
                // "Return this card and target land card ...": the source,
                // then the target.
                // "attached to a creature you control": chosen first (CR
                // 303.4f), then the created object.
                if let Some(Recipient::ChosenOf(i)) = attached {
                    let Some(f) = self.card.groups.get(usize::from(*i)) else {
                        return self.err("`chosen` names no filter");
                    };
                    let filter = self.filter(f);
                    out.push(CoreEffect::ChooseAct {
                        act: antikythera_core::card::ChooseAct::Choose,
                        filter,
                        count: antikythera_core::card::Num::N(1),
                        up_to: false,
                    });
                }
                let whats: Vec<CoreRecipient> = match what {
                    Recipient::SourceAndTarget(a) => {
                        vec![CoreRecipient::Source, r(Recipient::Target(*a))]
                    }
                    w => vec![r(*w)],
                };
                for what in whats {
                    out.push(CoreEffect::ReturnToBattlefield {
                        what,
                        counters: *counters,
                        tapped: *tapped,
                        under_you: *under_you,
                        under_opponent: *under_opponent,
                        attached: attached.map(r),
                        more: *more,
                        if_creature: *if_creature,
                        transformed: *transformed,
                    });
                    if *attacking {
                        out.push(CoreEffect::EnteredAttack);
                    }
                }
            }
            Effect::Regenerate { to } => out.push(CoreEffect::Regenerate { to: r(*to) }),
            // Assimilate: put it onto the battlefield under your control
            // with a +1/+1 counter, then it's a Borg artifact creature
            // (the permanent it became, `CreatedObject`).
            Effect::Assimilate { what } => {
                let put = Effect::ReturnToBattlefield {
                    what: *what,
                    counters: Some((antikythera_core::card::CounterKind::PlusOnePlusOne, 1)),
                    tapped: false,
                    under_you: true,
                    under_opponent: false,
                    attached: None,
                    put: true,
                    attacking: false,
                    additional: false,
                    more: None,
                    if_creature: false,
                    if_creature_late: false,
                    if_creature_way: false,
                    transformed: false,
                    owners: false,
                    front_up: false,
                    first: false,
                    enters_attacking: false,
                    no_zone: false,
                };
                self.effect(&put, out)?;
                let borg = self.pool.subtype("Borg");
                out.push(CoreEffect::Assimilated {
                    to: CoreRecipient::CreatedObject,
                    borg,
                });
            }
            Effect::Exile { what } => {
                for w in what {
                    out.push(CoreEffect::Exile { what: r(*w) });
                }
            }
            Effect::GraveyardToBattlefield {
                filter,
                tapped,
                all_graveyards,
                each_player,
                each,
                counters,
            } => {
                // `each player returns all ... card from their graveyard to
                // battlefield` (`each` with `each_player`): every player's,
                // none excluded.
                out.push(CoreEffect::GraveyardToBattlefield {
                    filter: self.filter(filter),
                    tapped: *tapped,
                    // `return all ... from all graveyards to battlefield
                    // under owners control` is every player's own.
                    all_graveyards: *all_graveyards && !*each_player,
                    each_player_not_this_way: *each_player && !*each,
                    each_player: *each_player && *each,
                    counters: *counters,
                });
            }
            Effect::GraveyardToHand {
                filter,
                each_player,
            } => out.push(CoreEffect::GraveyardToHand {
                filter: self.filter(filter),
                each_player: *each_player,
            }),
            Effect::CloakTop => out.push(CoreEffect::CloakTop {
                of: CoreRecipient::You,
            }),
            Effect::CloakTopOf(who) => out.push(CoreEffect::CloakTop { of: r(*who) }),
            Effect::Cloak(from) => out.push(CoreEffect::Cloak { from: *from }),
            Effect::ExilePile {
                what,
                graveyard_of,
                top,
                cloak,
                tapped,
            } => out.push(CoreEffect::ExilePile {
                what: what.map(r),
                graveyard_of: graveyard_of.as_ref().map(|(w, _)| r(*w)),
                filter: graveyard_of.as_ref().map(|(_, f)| self.filter(f)),
                top: *top,
                cloak: *cloak,
                tapped: *tapped,
            }),
            Effect::ExchangeControl { what } => match what[..] {
                [one] => out.push(CoreEffect::ExchangeControl { a: r(one), b: None }),
                [x, y] => out.push(CoreEffect::ExchangeControl {
                    a: r(x),
                    b: Some(r(y)),
                }),
                _ => return self.err("exchange control of two permanents"),
            },
            Effect::OpponentsCastFromHandOnly => out.push(CoreEffect::OpponentsCastFromHandOnly),
            // "If this spell was kicked, creatures can't attack this
            // turn." (Orim's Chant): no player's creatures may attack
            // anyone, those entering later included; a narrower group
            // gains "can't attack" until end of turn, as `all creature
            // can't attack`.
            Effect::CantAttackThisTurn {
                who: who @ Recipient::Group(i),
            } => {
                let all = self
                    .card
                    .groups
                    .get(usize::from(*i))
                    .map(|f| self.filter(f))
                    .is_some_and(|f| f == antikythera_core::card::ObjFilter::creatures());
                out.push(if all {
                    CoreEffect::CantAttackThisTurn {
                        who: antikythera_core::card::Recipient::EachPlayer,
                    }
                } else {
                    CoreEffect::Grant {
                        keywords: KeywordSet::of([antikythera_core::card::Keyword::CantAttack]),
                        to: r(*who),
                    }
                });
            }
            Effect::CantAttackThisTurn { who } => {
                out.push(CoreEffect::CantAttackThisTurn { who: r(*who) });
            }
            Effect::CantAttackYouThisTurn { who } => {
                out.push(CoreEffect::CantAttackYouThisTurn { who: r(*who) });
            }
            Effect::OwnerMayTop { what, damage } => {
                let Recipient::Target(t) = *what else {
                    return self.err("`owner may top` takes a target");
                };
                let owner = r(Recipient::OwnerOf(t));
                let put = |place| CoreEffect::PutInLibrary {
                    what: r(*what),
                    place,
                };
                out.push(CoreEffect::PlayerMay {
                    who: owner,
                    effects: vec![put(antikythera_core::card::LibraryPlace::Top)],
                    have_you: false,
                });
                out.push(CoreEffect::Otherwise(vec![put(
                    antikythera_core::card::LibraryPlace::Bottom,
                )]));
                out.push(CoreEffect::IfYouDo(vec![CoreEffect::DealDamage {
                    amount: Num::N(*damage),
                    to: owner,
                }]));
            }
            Effect::ControlPlayer { who, combat_only } => {
                out.push(CoreEffect::ControlPlayer {
                    who: r(*who),
                    combat_only: *combat_only,
                });
            }
            Effect::CrossReveal { who } => {
                out.push(CoreEffect::CrossReveal { who: r(*who) });
            }
            Effect::ExchangeLifeBetween { who } => {
                out.push(CoreEffect::ExchangeLifeBetween { who: r(*who) });
            }
            Effect::ExchangeLifePt {
                who,
                with,
                toughness,
            } => out.push(CoreEffect::ExchangeLifePt {
                who: r(*who),
                with: r(*with),
                toughness: *toughness,
            }),
            Effect::ExchangeLife { with } => {
                out.push(CoreEffect::ExchangeLife { with: r(*with) });
            }
            Effect::GiveControl {
                of,
                to,
                untap,
                they_own,
            } => {
                out.push(CoreEffect::GiveControl {
                    of: r(*of),
                    to: r(*to),
                    to_owners: *they_own,
                });
                if *untap {
                    out.push(CoreEffect::Untap { to: r(*of) });
                }
            }
            Effect::Airbend { what } => {
                for w in what {
                    out.push(CoreEffect::Airbend { what: r(*w) });
                }
            }
            Effect::ExileUntilHost { what, host } => out.push(CoreEffect::ExileUntilHost {
                what: r(*what),
                host: r(*host),
            }),
            Effect::ExileUntil { what } => out.push(CoreEffect::ExileLinked {
                what: r(*what),
                until: true,
            }),
            Effect::SuspendSpell(n) => out.push(CoreEffect::SuspendSpell(*n)),
            Effect::SuspendSelf(n) => out.push(CoreEffect::SuspendSelf(*n)),
            Effect::SuspendCard { what, n } => out.push(CoreEffect::SuspendCard {
                what: r(*what),
                n: *n,
            }),
            Effect::BattlefieldAndGraveyards { filter, to_hand } => {
                let f = self.filter(filter);
                out.push(CoreEffect::BattlefieldAndGraveyards {
                    group: self.pool.intern_filter(f),
                    to_hand: *to_hand,
                });
            }
            Effect::ExileAllHandsAndGraveyards => {
                out.push(CoreEffect::ExileFromHand {
                    count: antikythera_core::card::Num::N(1),
                    who: CoreRecipient::EachPlayer,
                    graveyard: false,
                    face: antikythera_core::card::ExileFace::default(),
                    all: true,
                    filter: None,
                });
                out.push(CoreEffect::ExileAllGraveyards);
            }
            Effect::ExileAllGraveyards | Effect::ExileAllCardsFromAllGraveyards => {
                out.push(CoreEffect::ExileAllGraveyards);
            }
            Effect::ExileOpponentsGraveyards => out.push(CoreEffect::ExileGraveyard {
                who: CoreRecipient::EachOpponent,
                filter: None,
                hand: false,
            }),
            Effect::ExileGraveyard { who, filter, hand } => out.push(CoreEffect::ExileGraveyard {
                who: r(*who),
                filter: filter.as_ref().map(|f| Box::new(self.filter(f))),
                hand: *hand,
            }),
            // "Hold for Ransom's controller sacrifices it": someone other
            // than the ability's controller sacrifices the granter.
            Effect::SacrificeBy {
                who,
                what: what @ (Recipient::Granter | Recipient::GranterIt),
            }
            | Effect::SacrificeBy {
                who: who @ Recipient::SourceController,
                what,
            } => out.push(CoreEffect::SacrificeBy {
                who: r(*who),
                what: r(*what),
            }),
            Effect::Sacrifice { what }
            | Effect::SacrificeBy { what, .. }
            | Effect::SacrificedByController { what } => {
                out.push(CoreEffect::Sacrifice { what: r(*what) });
            }
            Effect::TapOrUntap { to } => out.push(CoreEffect::TapOrUntap { to: r(*to) }),
            Effect::BanOwnerName { what } => out.push(CoreEffect::BanOwnerName { what: r(*what) }),
            Effect::ExileSameName { what, any, draw } => {
                out.push(CoreEffect::ExileSameName {
                    what: r(*what),
                    any: *any,
                    draw: *draw,
                });
            }
            Effect::ExileChosenName {
                who,
                limit,
                per_hand,
            } => {
                let per_hand = match per_hand {
                    None => None,
                    Some(crate::ast::PerHand::Draw) => {
                        Some(antikythera_core::card::PerHandExiled::Draw)
                    }
                    Some(crate::ast::PerHand::Create(token)) => {
                        let Some(t) = self.pool.lookup(token) else {
                            return self.err(format!("unknown token \"{token}\""));
                        };
                        Some(antikythera_core::card::PerHandExiled::Create(t))
                    }
                };
                out.push(CoreEffect::ExileChosenName {
                    who: r(*who),
                    limit: *limit,
                    per_hand,
                });
            }
            Effect::BanChosenName {
                opponents, lands, ..
            } => out.push(CoreEffect::BanChosenName {
                opponents: opponents.is_some(),
                lands: *lands,
            }),
            Effect::NextSpellLess(n) => out.push(CoreEffect::NextSpellLess(*n)),
            Effect::NextSpellFree(f) => {
                let f = self.filter(f);
                out.push(CoreEffect::NextSpellFree(f));
            }
            Effect::SpellsFreeThisTurn => {
                out.push(CoreEffect::SpellsFreeThisTurn(ObjFilter::default()));
            }
            Effect::SpellsMoreThisTurn(n) => out.push(CoreEffect::SpellsMoreThisTurn {
                who: antikythera_core::card::Recipient::TriggeringPlayer,
                more: *n,
                spells: ObjFilter::default(),
            }),
            Effect::SpellsCost {
                filter,
                opponents,
                n,
            } => {
                let spells = self.filter(filter);
                out.push(if *opponents {
                    CoreEffect::SpellsMoreThisTurn {
                        who: antikythera_core::card::Recipient::EachOpponent,
                        more: *n,
                        spells,
                    }
                } else {
                    CoreEffect::SpellsThisTurn {
                        spells,
                        less: antikythera_core::card::Num::N(*n),
                        grant: None,
                        next: false,
                    }
                });
            }
            Effect::OutsidePlayThisTurn => {
                // The sideboard's cards become objects as the game begins.
                self.pool.outside_play = true;
                out.push(CoreEffect::OutsidePlayThisTurn);
            }
            Effect::NextSpellHas { filter, keyword } => {
                let spells = self.filter(filter);
                out.push(CoreEffect::SpellsThisTurn {
                    spells,
                    less: Num::N(0),
                    grant: Some(Box::new(antikythera_core::card::SpellGrant {
                        keywords: KeywordSet::of([*keyword]),
                        ..Default::default()
                    })),
                    next: true,
                });
            }
            Effect::NextSpellFlash { filter, .. } => {
                let spells = self.filter(filter);
                out.push(CoreEffect::SpellsThisTurn {
                    spells,
                    less: Num::N(0),
                    grant: Some(Box::new(antikythera_core::card::SpellGrant {
                        keywords: KeywordSet::of([antikythera_core::card::Keyword::Flash]),
                        ..Default::default()
                    })),
                    next: true,
                });
            }
            Effect::NextSpellUncounterable => out.push(CoreEffect::NextSpellUncounterable),
            Effect::SpellBloodthirst(n) => out.push(CoreEffect::SpellBloodthirst {
                what: CoreRecipient::TriggeringObject,
                n: *n,
            }),
            Effect::SpellGains { what, keywords } => out.push(CoreEffect::SpellGains {
                what: r(*what),
                keywords: KeywordSet::of(keywords.iter().copied()),
            }),
            Effect::SpellEntersWith { what, count, kind } => {
                out.push(CoreEffect::SpellEntersWith {
                    what: r(*what),
                    count: *count,
                    kind: *kind,
                });
            }
            Effect::EntersWith { kind, count } => out.push(CoreEffect::EntersWith {
                kind: *kind,
                count: *count,
            }),
            Effect::SpellsThisTurn {
                filter,
                less,
                affinity,
                next,
            } => {
                let spells = self.filter(filter);
                let grant = affinity.as_ref().map(|f| {
                    Box::new(antikythera_core::card::SpellGrant {
                        affinity: Some(self.filter(f)),
                        ..Default::default()
                    })
                });
                out.push(CoreEffect::SpellsThisTurn {
                    spells,
                    less: *less,
                    grant,
                    next: *next,
                });
            }
            Effect::ExtraLandPlays(n) => out.push(CoreEffect::ExtraLandPlays(*n)),
            Effect::FaceDownSpellsLess(n) => out.push(CoreEffect::FaceDownSpellsLess(*n)),
            Effect::Goad { what, .. } => out.push(CoreEffect::Goad { what: r(*what) }),
            Effect::ExileOnLeave { what, .. } => {
                out.push(CoreEffect::ExileOnLeave { what: r(*what) });
            }
            Effect::TurnFaceUp { what } => out.push(CoreEffect::TurnFaceUp { what: r(*what) }),
            Effect::ColorOfChoiceHexproof { to } => {
                out.push(CoreEffect::OfChoice {
                    to: r(*to),
                    kind: antikythera_core::card::ChoiceKind::Color { except: None },
                    protection: false,
                    in_addition: false,
                });
                let abilities = antikythera_core::mana::Color::ALL.map(|c| {
                    self.pool.register_ability(AbilityDef::HexproofFrom(
                        antikythera_core::card::ObjFilter {
                            colors: Some(antikythera_core::mana::ColorSet::of([c])),
                            ..antikythera_core::card::ObjFilter::default()
                        },
                    ))
                });
                out.push(CoreEffect::HexproofFromChosen {
                    to: r(*to),
                    abilities,
                });
            }
            // "You may turn a creature you control face up.": the
            // controller chooses one (CR 608.2d), then it turns face up.
            // "Otherwise, put a +1/+1 counter on a Snail you control." (Wick,
            // the Whorled Mind): chosen as it resolves (CR 608.2d), then
            // the counters on it.
            Effect::CountersEachColor {
                kind,
                count,
                filter,
                win_at,
            } => out.push(CoreEffect::CountersEachColor {
                kind: *kind,
                count: *count,
                filter: self.filter(filter),
                win_at: *win_at,
            }),
            Effect::AddCountersChosen {
                kind,
                count,
                filter,
            } => {
                let filter = self.filter(filter);
                out.push(CoreEffect::PlayerChooses {
                    who: CoreRecipient::You,
                    filter,
                });
                out.push(CoreEffect::AddCounters {
                    kind: *kind,
                    count: *count,
                    to: CoreRecipient::CreatedObject,
                });
            }
            Effect::TurnFaceUpChosen { filter } => {
                // Only a face-down one can turn face up (CR 708.8).
                let mut filter = self.filter(filter);
                filter.status.face_down = true;
                out.push(CoreEffect::PlayerChooses {
                    who: CoreRecipient::You,
                    filter,
                });
                out.push(CoreEffect::TurnFaceUp {
                    what: CoreRecipient::CreatedObject,
                });
            }
            Effect::TurnFaceDown { what } => out.push(CoreEffect::TurnFaceDown { what: r(*what) }),
            Effect::FlickerWith { also } => {
                out.push(CoreEffect::FlickerWith {
                    also: self.filter(also),
                });
            }
            Effect::ReturnFaceDown {
                what,
                yours,
                either,
            } => {
                out.push(CoreEffect::ReturnFaceDown {
                    what: r(*what),
                    yours: *yours,
                    either: *either,
                });
            }
            Effect::ReturnFaceDownTurnUp { what } => {
                out.push(CoreEffect::ReturnFaceDownTurnUp { what: r(*what) });
            }
            Effect::RevealFaceDown { what } => {
                out.push(CoreEffect::RevealFaceDown { what: r(*what) });
            }
            Effect::LookAtFaceDown { what } => {
                out.push(CoreEffect::LookAtFaceDown { what: r(*what) });
            }
            Effect::LookAtPlayer { who } => out.push(CoreEffect::LookAtPlayer { who: r(*who) }),
            // CR 701.35a: until the detaining player's next turn.
            Effect::Detain { what, .. } => out.push(CoreEffect::UntilYourNextTurn {
                to: r(*what),
                parts: vec![Modification::AddKeywords(KeywordSet::DETAINED)],
            }),
            Effect::Tap { to } => {
                for t in to {
                    out.push(CoreEffect::Tap { to: r(*t) });
                }
            }
            Effect::BecomeBlocked { what } => {
                out.push(CoreEffect::BecomeBlocked { what: r(*what) });
            }
            Effect::RemoveFromCombat { what } => {
                out.push(CoreEffect::RemoveFromCombat { what: r(*what) });
            }
            Effect::Untap { to, .. } => {
                for t in to {
                    out.push(CoreEffect::Untap { to: r(*t) });
                }
            }
            Effect::Grant { keywords, to, .. } => out.push(CoreEffect::Grant {
                keywords: KeywordSet::of(keywords.iter().copied()),
                to: r(*to),
            }),
            Effect::GainControl { of, forever, .. } => out.push(CoreEffect::GainControl {
                of: r(*of),
                forever: *forever,
            }),
            Effect::Attach {
                what,
                to: to @ Recipient::ChosenOf(i),
            } => {
                // "attach it to a creature you control": chosen as it
                // resolves (CR 608.2d), then attached.
                let Some(f) = self.card.groups.get(usize::from(*i)) else {
                    return self.err("`chosen` names no filter");
                };
                let filter = self.filter(f);
                out.push(CoreEffect::ChooseAct {
                    act: antikythera_core::card::ChooseAct::Choose,
                    filter,
                    count: antikythera_core::card::Num::N(1),
                    up_to: false,
                });
                // "Search your library for an Equipment card, put it onto
                // the battlefield, attach it to a creature you control"
                // (Stonehewer Giant): the choice becomes the resolution's
                // object, so "that card" is the card put onto the
                // battlefield this way.
                let what = match r(*what) {
                    CoreRecipient::CreatedObject => CoreRecipient::PutOntoBattlefieldThisWay,
                    w => w,
                };
                out.push(CoreEffect::Attach { what, to: r(*to) });
            }
            Effect::Attach { what, to } => out.push(CoreEffect::Attach {
                what: r(*what),
                to: r(*to),
            }),
            Effect::Unattach { what } => out.push(CoreEffect::Unattach { what: r(*what) }),
            Effect::CreateToken {
                token,
                count,
                tapped,
                attacking,
                who,
                attached,
                sized,
                blocking,
                ..
            } => {
                let Some(token_ref) = self.pool.lookup(token) else {
                    return self.err(format!("unknown token \"{token}\""));
                };
                // CR 111.3: X fixed before the token exists.
                if let Some(n) = sized {
                    // "each equal to the total power of those creatures":
                    // the batch trigger's amount.
                    let batch = matches!(n, Num::Count(i)
                        if self.card.counts.get(usize::from(*i))
                            .is_some_and(|c| c.expr == crate::ast::CountExpr::BatchPower));
                    out.push(CoreEffect::TokenPtX(if batch { Num::ThatMuch } else { *n }));
                }
                if attached.is_some() && self.pool.get(token_ref).enchant().is_none() {
                    return self.err(format!("token \"{token}\" created attached is not an Aura"));
                }
                // "You and target opponent each create a Food token" (Oath
                // of the Grey Host): you, then the target, each their own.
                if let Some(Recipient::YouAndTarget(a)) = who {
                    if *attacking || attached.is_some() || blocking.is_some() || sized.is_some() {
                        return self.err("`you and target ... each create` takes a plain token");
                    }
                    for who in [CoreRecipient::You, r(Recipient::Target(*a))] {
                        out.push(CoreEffect::CreateToken {
                            token: token_ref,
                            count: *count,
                            who,
                            tapped: *tapped,
                            attached: None,
                        });
                    }
                    return Ok(());
                }
                out.push(CoreEffect::CreateToken {
                    token: token_ref,
                    count: *count,
                    who: who.map_or(CoreRecipient::You, r),
                    tapped: *tapped,
                    attached: attached.map(r),
                });
                // CR 508.4: "that's tapped and attacking".
                if *attacking {
                    out.push(CoreEffect::CreatedAttack);
                }
                // "that's blocking that creature".
                if let Some(b) = blocking {
                    out.push(CoreEffect::CreatedBlock { what: r(*b) });
                }
            }
            Effect::CreateTokenCopy {
                of,
                except,
                count,
                tapped,
                attacking,
                who,
                each_opponent,
                alt_except,
                ..
            } => {
                // `with exceptions alt`: the `except alt` block's holder.
                let except_from = if *alt_except {
                    let key = format!("{} (except alt)", self.card.name);
                    let Some(x) = self.pool.lookup(&key) else {
                        return self.err("`with exceptions alt` needs an `except alt` block");
                    };
                    Some(x)
                } else if *except && self.granting {
                    // Splinter Twin: the granting card's exceptions.
                    self.pool.lookup(&format!("{} (except)", self.card.name))
                } else {
                    None
                };
                out.push(CoreEffect::CreateTokenCopy {
                    of: r(*of),
                    except: *except,
                    count: *count,
                    tapped: *tapped,
                    who: who.map(r),
                    except_from,
                });
                // CR 508.4: "a tapped and attacking token that's a copy".
                if *each_opponent {
                    out.push(CoreEffect::CreatedAttackOpponent);
                } else if *attacking {
                    out.push(CoreEffect::CreatedAttack);
                }
            }
            Effect::CastCopy {
                what,
                free,
                many,
                times,
                ..
            } => out.push(CoreEffect::CastCopy {
                what: r(*what),
                free: *free,
                times: *times,
                among: match many {
                    crate::ast::CopyMany::One | crate::ast::CopyMany::Any => {
                        antikythera_core::card::CopyAmong::Each
                    }
                    crate::ast::CopyMany::UpTo(n) => antikythera_core::card::CopyAmong::UpTo(*n),
                    crate::ast::CopyMany::Must => antikythera_core::card::CopyAmong::Must,
                    crate::ast::CopyMany::TotalMv(n) => {
                        antikythera_core::card::CopyAmong::TotalMv(*n)
                    }
                },
            }),
            Effect::CopyForEachTarget { among, one, .. } => {
                out.push(CoreEffect::CopyForEachTarget {
                    among: r(*among),
                    one: *one,
                });
            }
            Effect::CopySpells {
                what,
                times,
                new_targets,
                except,
                ..
            } => out.push(CoreEffect::CopySpells {
                what: r(*what),
                times: *times,
                new_targets: *new_targets,
                except: *except,
            }),
            Effect::BecomeCopy {
                of,
                except,
                who,
                until,
            } => {
                // "become a copy of another creature you control": the
                // controller chooses it as the effect resolves (CR 608.2d);
                // the chosen permanent is the created object.
                if let Recipient::ChosenOf(i) = of {
                    let Some(f) = self.card.groups.get(usize::from(*i)) else {
                        return self.err("`chosen` names no filter");
                    };
                    let filter = self.filter(f);
                    out.push(CoreEffect::ChooseAct {
                        act: antikythera_core::card::ChooseAct::Choose,
                        filter,
                        count: antikythera_core::card::Num::N(1),
                        up_to: false,
                    });
                }
                out.push(CoreEffect::BecomeCopy {
                    of: r(*of),
                    except: *except,
                    who: (!matches!(
                        who,
                        Recipient::Source | Recipient::SourceNamed | Recipient::SourceIt
                    ))
                    .then(|| r(*who)),
                    until: *until,
                });
            }
            Effect::Counter { to, dest } => out.push(CoreEffect::Counter {
                to: r(*to),
                dest: *dest,
            }),
            Effect::ChangeTarget { what } => out.push(CoreEffect::ChangeTarget { what: r(*what) }),
            Effect::TypeChange {
                to,
                add,
                types,
                supertype,
            } => out.push(CoreEffect::TypeChange {
                to: r(*to),
                add: *add,
                types: antikythera_core::card::TypeSet::of(types.iter().copied()),
                supertype: *supertype,
            }),
            Effect::ChangeTargetTo { what, to } => out.push(CoreEffect::ChangeTargetTo {
                what: r(*what),
                to: r(*to),
            }),
            Effect::ChangeTargetToThis { what, a } => out.push(CoreEffect::ChangeTargetToThis {
                what: r(*what),
                a: *a,
            }),
            Effect::NewTargets { what, how } => out.push(CoreEffect::NewTargets {
                what: r(*what),
                how: *how,
            }),
            Effect::CounterUnlessPays {
                to,
                mana,
                x,
                dest,
                discard,
            } => {
                out.push(CoreEffect::CounterUnlessPays {
                    to: r(*to),
                    mana: mana.clone(),
                    x: *x,
                    dest: *dest,
                    discard: *discard,
                });
            }
            Effect::Scry(n) => out.push(CoreEffect::Scry {
                count: *n,
                who: CoreRecipient::You,
            }),
            Effect::Fateseal(n) => out.push(CoreEffect::Fateseal { count: *n }),
            Effect::ExchangeHandGraveyard => out.push(CoreEffect::ExchangeHandGraveyard),
            Effect::RedistributeLife => out.push(CoreEffect::RedistributeLife),
            Effect::BecomeDayNight { night } => {
                out.push(CoreEffect::BecomeDayNight { night: *night });
            }
            Effect::ScryEach { who, count, .. } => out.push(CoreEffect::Scry {
                count: *count,
                who: r(*who),
            }),
            Effect::AddMana(m) => out.push(CoreEffect::AddMana(m.clone())),
            Effect::AddManaOneOf(m) => out.push(CoreEffect::AddManaOneOf(m.clone())),
            // "Choose a color. Add one mana of that color for each ...":
            // one color chosen as the mana is added, as for "X mana of any
            // one color".
            Effect::AddManaTimes {
                mana: Mana::Chosen,
                count: count @ Num::Count(_),
            } => out.push(CoreEffect::AddManaTimes {
                mana: Mana::Any,
                count: *count,
            }),
            Effect::AddManaTimes { mana, count } => out.push(CoreEffect::AddManaTimes {
                mana: *mana,
                count: *count,
            }),
            // The resolution's color (`Chosen` with a count: the engine
            // reads the color `choose color` chose).
            Effect::AddManaResolvedColor { count } => out.push(CoreEffect::AddManaTimes {
                mana: Mana::Chosen,
                count: *count,
            }),
            Effect::AddManaCombination {
                count,
                colors,
                different,
                ..
            } => out.push(CoreEffect::AddManaCombination {
                count: *count,
                colors: *colors,
                different: *different,
            }),
            Effect::AddManaTwoColors(n) => out.push(CoreEffect::AddManaTwoColors(*n)),
            Effect::AddManaLandCould {
                whose,
                basic,
                any_type,
                gate,
                times,
            } => out.push(CoreEffect::AddManaLandCould {
                whose: *whose,
                basic: *basic,
                any_type: *any_type,
                gate: *gate,
                times: *times,
            }),
            Effect::AddManaProduced => out.push(CoreEffect::AddManaProduced),
            Effect::AddManaExiledColors => out.push(CoreEffect::AddManaExiledColors),
            Effect::AddManaOneOfTimes { mana, count, each } => {
                let mut colors = antikythera_core::mana::ColorSet::COLORLESS;
                for m in mana {
                    if let Mana::Colored(c) = m {
                        colors = colors.with(*c);
                    }
                }
                let count = *count;
                out.push(if *each {
                    CoreEffect::AddManaCombination {
                        count,
                        colors,
                        different: false,
                    }
                } else {
                    CoreEffect::AddManaOneOfTimes { colors, count }
                });
            }
            Effect::AddManaColorsAmong(f) => {
                out.push(CoreEffect::AddManaColorsAmong(self.filter(f)));
            }
            Effect::AddManaCraftColors => out.push(CoreEffect::AddManaEachExiledColor),
            Effect::AddManaColorAmong { filter, graveyard } => {
                out.push(CoreEffect::AddManaColorAmong {
                    filter: self.filter(filter),
                    graveyard: *graveyard,
                });
            }
            Effect::AddManaSourceColor => out.push(CoreEffect::AddManaSourceColor),
            Effect::DoublePool => out.push(CoreEffect::DoublePool),
            Effect::SpellGainsForever(keywords) => out.push(CoreEffect::SpellGainsForever(
                KeywordSet::of(keywords.iter().copied()),
            )),
            Effect::SpellUncounterable => out.push(CoreEffect::SpellUncounterable),
            Effect::TargetUncounterable(to) => {
                out.push(CoreEffect::TargetUncounterable(r(*to)));
            }
            Effect::AddManaCommander { rider } => {
                out.push(CoreEffect::AddManaCommander { rider: *rider });
            }
            Effect::PumpVar {
                power,
                toughness,
                times,
                to,
            } => out.push(CoreEffect::PumpVar {
                power: *power,
                toughness: *toughness,
                times: *times,
                to: r(*to),
            }),
            Effect::PumpXy { x, y, to } => {
                out.push(CoreEffect::PumpVar {
                    power: 1,
                    toughness: 0,
                    times: *x,
                    to: r(*to),
                });
                out.push(CoreEffect::PumpVar {
                    power: 0,
                    toughness: 1,
                    times: *y,
                    to: r(*to),
                });
            }
            // "Shuffle this creature and target creature ... into their
            // owners' libraries": each into its owner's library.
            Effect::PutInLibrary {
                what: Recipient::SourceAndTarget(a),
                place,
                ..
            } => {
                // CR 400.7: a source that has left isn't moved (Void
                // Stalker, Floodpits Drowner).
                for what in [CoreRecipient::SourcePermanent, r(Recipient::Target(*a))] {
                    out.push(CoreEffect::PutInLibrary {
                        what,
                        place: *place,
                    });
                }
            }
            // "Put this creature and each creature it's blocking on top of
            // their owners' libraries, then those players shuffle."
            // (Gomazoa): the group first, while its combat relation to
            // the source still restricts it (CR 113.7a), then the source.
            Effect::PutInLibrary {
                what: Recipient::SourceAnd(g),
                place,
                ..
            } => {
                for what in [r(Recipient::Group(*g)), CoreRecipient::Source] {
                    out.push(CoreEffect::PutInLibrary {
                        what,
                        place: *place,
                    });
                }
            }
            Effect::PutInGraveyard(what, _) => {
                out.push(CoreEffect::PutInGraveyard { what: r(*what) });
            }
            Effect::PutInLibrary { what, place, .. } => out.push(CoreEffect::PutInLibrary {
                what: r(*what),
                place: *place,
            }),
            Effect::SacrificeChosen {
                who,
                count,
                filter,
                and,
                ..
            } => {
                let filter = self.filter(filter);
                out.push(CoreEffect::SacrificeChosen {
                    who: r(*who),
                    filter,
                    count: *count,
                });
                // "an artifact and a land of their choice": the second
                // choice after the first (no permanent is both chosen).
                if let Some(b) = and {
                    let (count, filter) = &**b;
                    let filter = self.filter(filter);
                    out.push(CoreEffect::SacrificeChosen {
                        who: r(*who),
                        filter,
                        count: *count,
                    });
                }
            }
            Effect::CastFree {
                what,
                filter,
                max,
                exile,
                play,
                more,
                exile_words: _,
                among: _,
            } => {
                let filter = filter.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::CastFree {
                    what: what.map(r),
                    filter,
                    max_mv: *max,
                    exile: *exile,
                    play: *play,
                    more: *more,
                });
            }
            Effect::IsNow { to, types } => out.push(CoreEffect::Animate {
                to: r(*to),
                types: TypeSet::of(types.iter().copied()),
                subtypes: self.subtypes(&[]),
                pt: None,
                colors: None,
                keywords: KeywordSet::NONE,
                indefinite: true,
                loses_abilities: false,
                in_addition: false,
                supertype: None,
                name: None,
                size: None,
            }),
            // Layer 6 alone: an animation that only removes abilities.
            Effect::LoseAllAbilities { to, indefinite } => out.push(CoreEffect::Animate {
                to: r(*to),
                types: TypeSet::of([]),
                subtypes: self.subtypes(&[]),
                pt: None,
                colors: None,
                keywords: KeywordSet::NONE,
                indefinite: *indefinite,
                loses_abilities: true,
                in_addition: false,
                supertype: None,
                name: None,
                size: None,
            }),
            Effect::Strip { keywords, to } => out.push(CoreEffect::Strip {
                keywords: KeywordSet::of(keywords.iter().copied()),
                to: r(*to),
            }),
            Effect::RevealRandom { who } => out.push(CoreEffect::RevealRandom { who: r(*who) }),
            Effect::RevealHand { who } | Effect::LookAtHand { who } => {
                out.push(CoreEffect::RevealHand { who: r(*who) });
            }
            Effect::DiscardRandom { count, who, .. } => out.push(CoreEffect::DiscardRandom {
                count: *count,
                who: r(who.unwrap_or(Recipient::You)),
            }),
            Effect::RollDie { sides, rows } => {
                let Ok(sides) = u8::try_from(*sides) else {
                    return self.err("a die has at most 255 sides");
                };
                let mut core_rows = Vec::with_capacity(rows.len());
                for row in rows {
                    let byte = |n: u32| u8::try_from(n).unwrap_or(u8::MAX);
                    core_rows.push(antikythera_core::card::DieRow {
                        lo: byte(row.lo),
                        hi: row.hi.map_or(u8::MAX, byte),
                        effects: self.sentences(&row.effects)?,
                    });
                }
                out.push(CoreEffect::RollDie {
                    sides,
                    rows: core_rows,
                });
            }
            // Wording: the target is the ability's, chosen as it is put on
            // the stack.
            Effect::ChooseTarget(r) => self.chose_target = Some(*r),
            Effect::FlipCoin => out.push(CoreEffect::FlipCoin {
                won: Vec::new(),
                lost: Vec::new(),
                no_call: false,
            }),
            // "If it comes up heads, ..." / "If it comes up tails, ..."
            // (Odds // Ends): a flip with no call.
            Effect::IfFlipHeads(inner) | Effect::IfFlipTails(inner) => {
                let heads = matches!(e, Effect::IfFlipHeads(_));
                let then = self.sentences(inner)?;
                match out.last_mut() {
                    Some(CoreEffect::FlipCoin { won, lost, no_call })
                        if (*no_call || (won.is_empty() && lost.is_empty()))
                            && if heads {
                                won.is_empty()
                            } else {
                                lost.is_empty()
                            } =>
                    {
                        *no_call = true;
                        *if heads { won } else { lost } = then;
                    }
                    _ => return self.err("`if heads` / `if tails` needs a `flip coin` before it"),
                }
            }
            Effect::FlipCoins(n) => out.push(CoreEffect::FlipCoins(*n)),
            Effect::FlipUntilLose => out.push(CoreEffect::FlipUntilLose),
            Effect::FlipUntilLoseOrStop => {
                out.push(CoreEffect::FlipUntilLoseOrStop { tiers: Vec::new() });
            }
            Effect::IfWonFlips(n, inner) => {
                let then = self.sentences(inner)?;
                match out.last_mut() {
                    Some(CoreEffect::FlipUntilLoseOrStop { tiers })
                        if tiers.len() + 1 == usize::from(*n) =>
                    {
                        tiers.push(then);
                    }
                    _ => {
                        return self.err(
                            "`if won N flips` needs `flip coin until lose or stop` and the tiers in order",
                        );
                    }
                }
            }
            Effect::DestroyOnTails(to) => out.push(CoreEffect::DestroyOnTails { to: r(*to) }),
            Effect::ScrambleControl(of) => out.push(CoreEffect::ScrambleControl { of: r(*of) }),
            Effect::RandomGraveyardCard => out.push(CoreEffect::RandomGraveyardCard),
            Effect::RevealRandomLandOrCast(who) => {
                out.push(CoreEffect::RevealRandomLandOrCast { who: r(*who) });
            }
            Effect::ReorderGraveyard => out.push(CoreEffect::ReorderGraveyard),
            Effect::SearchRandomOfDifferent { filter, n } => {
                out.push(CoreEffect::SearchRandomOfDifferent {
                    filter: self.filter(filter),
                    n: *n,
                });
            }
            Effect::IfRolledAtLeast(n, inner) => {
                let then = self.sentences(inner)?;
                out.push(CoreEffect::IfRolledAtLeast(*n, then));
            }
            Effect::SacrificeRandomUntilLand(who) => {
                out.push(CoreEffect::SacrificeRandomUntilLand { who: r(*who) });
            }
            Effect::FlipDamageUntilHeads(with) => {
                out.push(CoreEffect::FlipDamageUntilHeads { with: r(*with) });
            }
            Effect::LookExileRandom { look, exile } => out.push(CoreEffect::LookExileRandom {
                look: *look,
                exile: *exile,
            }),
            Effect::RevealRandomDiscardNonland { who, count } => {
                out.push(CoreEffect::RevealRandomDiscardNonland {
                    who: r(*who),
                    count: *count,
                });
            }
            Effect::Clash => out.push(CoreEffect::Clash { won: Vec::new() }),
            // What winning the clash just before does.
            Effect::IfWonClash(inner) => {
                let then = self.sentences(inner)?;
                match out.last_mut() {
                    Some(CoreEffect::Clash { won }) if won.is_empty() => *won = then,
                    // "you may clash with an opponent. If you win, ..."
                    // (Sentry Oak): declined, there is no clash to win.
                    Some(CoreEffect::YouMay(may)) if matches!(may.last(), Some(CoreEffect::Clash { won }) if won.is_empty()) => {
                        if let Some(CoreEffect::Clash { won }) = may.last_mut() {
                            *won = then;
                        }
                    }
                    _ => return self.err("`if you win` needs a `clash` before it"),
                }
            }
            Effect::Vote(words) => out.push(CoreEffect::Vote {
                options: u8::try_from(words.len()).unwrap_or(u8::MAX),
                words: words.clone(),
            }),
            Effect::VoteReturn(f) => out.push(CoreEffect::VoteReturn {
                filter: self.filter(f),
            }),
            // "When you win the flip, ..." / "When you lose the flip, ...":
            // the reflexive ability goes in the flip's branch (CR 603.12),
            // the flip being the last effect so far or the last of an "if
            // you do" just before.
            Effect::WhenFlip { won, reflexive } => {
                let mut tmp = Vec::new();
                self.effect(reflexive, &mut tmp)?;
                let mut last = out.last_mut();
                if let Some(CoreEffect::IfYouDo(inner)) = last {
                    last = inner.last_mut();
                }
                match last {
                    Some(CoreEffect::FlipCoin { won: w, lost, .. }) => {
                        if *won { w } else { lost }.extend(tmp);
                    }
                    _ => {
                        return self.err("`when you win the flip` needs a `flip coin` before it");
                    }
                }
            }
            // What winning the flip just before does.
            // What losing the flip just before does.
            Effect::IfLostFlip(inner) => {
                let then = self.sentences(inner)?;
                match out.last_mut() {
                    Some(CoreEffect::FlipCoin {
                        lost,
                        no_call: false,
                        ..
                    }) if lost.is_empty() => *lost = then,
                    _ => return self.err("`if you lose the flip` needs a `flip coin` before it"),
                }
            }
            Effect::IfWonFlip(inner) => {
                let then = self.sentences(inner)?;
                match out.last_mut() {
                    Some(CoreEffect::FlipCoin {
                        won,
                        no_call: false,
                        ..
                    }) if won.is_empty() => *won = then,
                    _ => return self.err("`if you win the flip` needs a `flip coin` before it"),
                }
            }
            Effect::PlayerChooses { who, filter } => out.push(CoreEffect::PlayerChooses {
                who: r(*who),
                filter: self.filter(filter),
            }),
            Effect::ChooseFor {
                who,
                by,
                filter,
                count,
                up_to,
                types,
                each_type,
                among,
                total_power,
            } => {
                use antikythera_core::card::{CardType as T, ChooseSlot};
                let Num::N(n) = count else {
                    return self.err("a choice for each player counts a fixed number");
                };
                let count = u8::try_from(*n).unwrap_or(u8::MAX);
                let base = self.filter(filter);
                let typed = |t: T| {
                    let mut f = base.clone();
                    f.types = f.types.with(t);
                    ChooseSlot {
                        filter: f,
                        count: 1,
                    }
                };
                let slots: Vec<ChooseSlot> = if *each_type {
                    // CR 110.4: the permanent types.
                    [
                        T::Artifact,
                        T::Battle,
                        T::Creature,
                        T::Enchantment,
                        T::Land,
                        T::Planeswalker,
                    ]
                    .into_iter()
                    .map(typed)
                    .collect()
                } else if types.is_empty() {
                    vec![ChooseSlot {
                        filter: base.clone(),
                        count,
                    }]
                } else {
                    types.iter().map(|t| typed(*t)).collect()
                };
                let among = among.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::ChooseFor(Box::new(
                    antikythera_core::card::ChooseFor {
                        who: Some(r(*who)),
                        by_you: !matches!(
                            by,
                            crate::ast::ChooseBy::Each | crate::ast::ChooseBy::StartingWithYou
                        ),
                        slots,
                        among,
                        up_to: *up_to,
                        total_power: *total_power,
                        starting_with_you: *by == crate::ast::ChooseBy::StartingWithYou,
                    },
                )));
                // "For each player, destroy up to one nonbasic land that
                // player controls.": what was chosen.
                if *by == crate::ast::ChooseBy::Destroy {
                    out.push(CoreEffect::Destroy {
                        to: CoreRecipient::ThoseObjects,
                    });
                }
            }
            Effect::CantBeTargeted { what, ban } => out.push(CoreEffect::CantBeTargeted {
                what: r(*what),
                ban: *ban,
            }),
            Effect::PickTarget {
                first,
                by_controller,
                act,
                wording,
            } => out.push(CoreEffect::PickTarget {
                first: u8::try_from(target_index(self.tmap, *first)).unwrap_or(u8::MAX),
                by_controller: *by_controller,
                act: *act,
                wording: *wording,
            }),
            Effect::ExileChosen {
                who,
                count,
                filter,
                graveyard,
                ..
            } => {
                out.push(CoreEffect::ExileChosen {
                    who: r(*who),
                    filter: self.filter(filter),
                    count: *count,
                });
                if *graveyard {
                    out.push(CoreEffect::ExileGraveyard {
                        who: r(*who),
                        filter: None,
                        hand: false,
                    });
                }
            }
            Effect::ExileFromHand {
                count,
                who,
                graveyard,
                face,
                all,
                filter,
                ..
            } => out.push(CoreEffect::ExileFromHand {
                count: *count,
                who: r(*who),
                graveyard: *graveyard,
                face: *face,
                all: *all,
                filter: filter.as_ref().map(|f| self.filter(f)),
            }),
            Effect::ExileLibrary {
                who, keep, face, ..
            } => out.push(CoreEffect::ExileLibrary {
                who: who.map_or(CoreRecipient::You, r),
                keep: *keep,
                face: *face,
            }),
            Effect::DrawDiscardDrawn { draw, discard } => {
                out.push(CoreEffect::DrawDiscardDrawn {
                    draw: *draw,
                    discard: *discard,
                });
            }
            Effect::ExileFromGraveyardOrHand {
                who,
                filter,
                hand_only,
            } => {
                out.push(CoreEffect::ExileFromGraveyardOrHand {
                    who: r(*who),
                    filter: self.filter(filter),
                    hand_only: *hand_only,
                });
            }
            Effect::DiscardChosen {
                who,
                filter,
                may,
                exile,
                until,
                top,
                place,
                reveal,
                words,
                ..
            } => {
                let filter = filter.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::DiscardChosen {
                    who: r(*who),
                    filter,
                    optional: *may,
                    exile: exile.is_some(),
                    until: *until,
                    top: *top,
                    place: *place,
                    battlefield: *words == crate::ast::HandWords::Battlefield,
                    picks: if matches!(
                        words,
                        crate::ast::HandWords::TopTwo | crate::ast::HandWords::JoinedTwo
                    ) {
                        2
                    } else {
                        0
                    },
                    reveal: *reveal,
                });
            }
            Effect::Transform { what } => out.push(CoreEffect::Transform { what: r(*what) }),
            Effect::DiscardAllButOne(who) => out.push(CoreEffect::DiscardAllButOne(r(*who))),
            Effect::Flip { what } => out.push(CoreEffect::Flip { what: r(*what) }),
            Effect::Meld { partner, into, pay } => {
                let meld = CoreEffect::Meld {
                    partner: partner.as_str().into(),
                    into: into.as_str().into(),
                };
                // "you may pay {3}{B}{G}. If you do, exile them, then meld
                // them into ...": the payment, then the meld.
                if let Some(mana) = pay {
                    out.push(CoreEffect::YouMay(vec![CoreEffect::Pay {
                        mana: mana.clone(),
                        life: 0,
                        any_times: false,
                        life_count: None,
                        max_times: 0,
                    }]));
                    out.push(CoreEffect::IfYouDo(vec![meld]));
                } else {
                    out.push(meld);
                }
            }
            Effect::Search {
                count,
                up_to,
                to,
                graveyard,
                name,
                or_card,
                more: None,
                ..
            } if (*graveyard || name.is_some())
                && (*count != Num::N(1)
                    || *up_to
                    || *or_card != crate::ast::OrCard::No
                    || !matches!(
                        to,
                        antikythera_core::card::SearchTo::Hand
                            | antikythera_core::card::SearchTo::Battlefield { .. }
                    )) =>
            {
                return self.err(
                    "`search library or graveyard` and `card named \"...\"` find one card for a hand or the battlefield",
                );
            }
            // "Search target opponent's library ...": what is found goes
            // onto the battlefield under the searcher's control, into its
            // owner's graveyard, or into exile; nothing else.
            Effect::Search {
                to,
                who,
                may,
                reveal,
                graveyard,
                name,
                more: Some(m),
                ..
            } if m.library.is_some()
                && (!matches!(
                    to,
                    antikythera_core::card::SearchTo::Battlefield { .. }
                        | antikythera_core::card::SearchTo::Graveyard
                        | antikythera_core::card::SearchTo::Exile
                        | antikythera_core::card::SearchTo::ExileFaceDown
                ) || who.is_some()
                    || *may
                    || *reveal
                    || *graveyard
                    || name.is_some()
                    || **m
                        != crate::ast::SearchMore {
                            library: m.library,
                            wording: m.wording,
                            ..crate::ast::SearchMore::default()
                        }
                    || !matches!(
                        m.wording,
                        crate::ast::SearchWording::Plain
                            | crate::ast::SearchWording::Unshuffled
                            | crate::ast::SearchWording::Sentence
                    )) =>
            {
                return self.err(
                    "`search library of <player>` finds cards for the battlefield, a graveyard or exile, with nothing more",
                );
            }
            Effect::Search {
                count,
                up_to,
                more: Some(m),
                ..
            } if !m.slots.is_empty() && (*count != Num::N(1) || *up_to) => {
                return self
                    .err("a search for several differently-filtered cards finds one of each");
            }
            Effect::Search {
                filter,
                count,
                to,
                reveal,
                who,
                may,
                graveyard,
                name,
                more,
                ..
            } => {
                let more = more.as_ref().map(|m| {
                    Box::new(antikythera_core::card::SearchMore {
                        slots: m
                            .slots
                            .iter()
                            .map(|(f, n)| (self.filter(f), n.as_deref().map(Box::from)))
                            .collect(),
                        hand: !matches!(
                            m.zones,
                            crate::ast::SearchZones::Library
                                | crate::ast::SearchZones::LibraryAnd
                                | crate::ast::SearchZones::GraveyardLibrary
                        ),
                        all: matches!(
                            m.zones,
                            crate::ast::SearchZones::HandAnd | crate::ast::SearchZones::LibraryAnd
                        ),
                        different_names: m.different_names,
                        split: m.split.as_ref().map(|(f, to)| (self.filter(f), *to)),
                        pick: m
                            .pick
                            .map(|(n, by, chosen)| antikythera_core::card::SearchPick {
                                n,
                                by: by.map(r),
                                chosen,
                            }),
                        counters: m.counters.map(|(k, n, _)| (k, n)),
                        library: m.library.map(r),
                        attach: m.attach.map(r),
                        split_cond: m.split_cond.as_ref().map(|(c, to, may)| {
                            let c = self.static_cond(c);
                            (self.pool.intern_condition(c), *to, *may)
                        }),
                        // "Put two of them onto the battlefield tapped and
                        // the other into your hand" (`of them`, up to 3).
                        field_all_but_one: m.wording == crate::ast::SearchWording::OfThem
                            && *to == antikythera_core::card::SearchTo::BattlefieldAndHand
                            && matches!(count, Num::N(n) if *n > 2),
                    })
                });
                out.push(CoreEffect::Search {
                    filter: self.filter(filter),
                    count: *count,
                    to: *to,
                    who: who.map_or(CoreRecipient::You, r),
                    may: *may,
                    reveal: *reveal,
                    graveyard: *graveyard,
                    name: name.as_deref().map(Box::from),
                    more: more.filter(|m| **m != antikythera_core::card::SearchMore::default()),
                });
            }
            Effect::Investigate(_) | Effect::Investigates(_) | Effect::InvestigateCount { .. } => {
                let Some(token) = self.pool.lookup("Clue") else {
                    return self.err("unknown token \"Clue\" (cards/tokens/clue.card)");
                };
                let (n, who) = match e {
                    Effect::Investigates(w) => (Num::N(1), r(*w)),
                    Effect::Investigate(n) => (Num::N(*n), CoreRecipient::You),
                    Effect::InvestigateCount { count, .. } => (*count, CoreRecipient::You),
                    _ => unreachable!(),
                };
                out.push(CoreEffect::CreateToken {
                    token,
                    count: n,
                    who,
                    tapped: false,
                    attached: None,
                });
            }
            Effect::Surveil(n) | Effect::SurveilYou(n) => {
                out.push(CoreEffect::Surveil { count: *n });
            }
            // CR 701.48a: with no Lesson outside the game, "discard a card
            // to draw a card", which the player may do.
            Effect::Learn => {
                let discard = Sentence::new(vec![Effect::Discard {
                    count: Num::N(1),
                    who: None,
                }]);
                let draw = Sentence::new(vec![Effect::DrawCards {
                    count: Num::N(1),
                    who: None,
                }]);
                out.push(CoreEffect::YouMay(self.sentences(&[discard])?));
                out.push(CoreEffect::IfYouDo(self.sentences(&[draw])?));
            }
            Effect::DoublePt {
                to,
                toughness,
                triple,
                times,
                ..
            } => {
                let d = CoreEffect::DoublePt {
                    to: r(*to),
                    toughness: *toughness,
                    triple: *triple,
                };
                // "double target creature's power X times" (Exponential
                // Growth): one doubling after another (CR 701.10a).
                out.push(match times {
                    Some(n) => CoreEffect::Repeat {
                        extra: *n,
                        effects: vec![d],
                        exact: true,
                    },
                    None => d,
                });
            }
            Effect::DoubleCounters { kind, to } => out.push(CoreEffect::DoubleCounters {
                kind: *kind,
                to: r(*to),
            }),
            Effect::DoubleLife { who } => out.push(CoreEffect::DoubleLife { who: r(*who) }),
            Effect::LifeBecomesHalfStarting { who } => {
                out.push(CoreEffect::LifeBecomesHalfStarting { who: r(*who) });
            }
            Effect::LifeBecomes { who, to } => {
                out.push(CoreEffect::LifeBecomes {
                    who: r(*who),
                    to: *to,
                });
            }
            Effect::WinGame { who } => out.push(CoreEffect::WinGame { who: r(*who) }),
            Effect::ChooseExiledPlay(f) => out.push(CoreEffect::ChooseExiledPlay {
                filter: self.filter(f),
            }),
            Effect::NoMaxHandSize {
                who,
                until_next_turn,
            } => out.push(CoreEffect::NoMaxHandSize {
                who: r(*who),
                until_next_turn: *until_next_turn,
            }),
            Effect::EnterTappedAttacking => {
                return self.err(
                    "`they enter tapped and attacking` follows a sentence creating tokens, after `if <condition>,`",
                );
            }
            Effect::Discard { count, who } => out.push(CoreEffect::Discard {
                count: *count,
                who: who.map_or(CoreRecipient::You, r),
            }),
            Effect::HandToLibrary {
                count,
                who,
                bottom,
                shuffle,
            } => {
                out.push(CoreEffect::HandToLibrary {
                    count: *count,
                    who: who.map_or(CoreRecipient::You, r),
                    bottom: *bottom,
                    shuffle: *shuffle,
                });
            }
            Effect::ShuffleZone {
                who,
                of,
                hand,
                both,
                filter,
                this,
                permanents,
                ..
            } => {
                let filter = filter.as_ref().map(|f| self.filter(f));
                // "Shuffle this artifact and your graveyard into their
                // owner's library" (CR 701.24): the source goes into its
                // owner's library first, then the one shuffle.
                if *this {
                    out.push(CoreEffect::PutInLibrary {
                        what: CoreRecipient::Source,
                        place: antikythera_core::card::LibraryPlace::Top,
                    });
                }
                out.push(CoreEffect::ShuffleIntoLibrary {
                    who: who.or(*of).map_or(CoreRecipient::You, r),
                    hand: *hand,
                    both: *both,
                    filter,
                    permanents: *permanents,
                });
            }
            // "Then those creatures fight each other." (CR 701.14a): the
            // first two of the group.
            Effect::Fight {
                a: Recipient::ThoseTargets(i, _) | Recipient::ChosenTargets(i, _),
                b: Recipient::ThoseTargets(..) | Recipient::ChosenTargets(..),
            } => out.push(CoreEffect::Fight {
                a: r(Recipient::Target(*i)),
                b: r(Recipient::Target(i + 1)),
            }),
            Effect::Fight { a, b } => out.push(CoreEffect::Fight { a: r(*a), b: r(*b) }),
            Effect::ToughnessEachOther(
                Recipient::ThoseTargets(i, _) | Recipient::ChosenTargets(i, _),
            ) => out.push(CoreEffect::ToughnessEachOther {
                a: r(Recipient::Target(*i)),
                b: r(Recipient::Target(i + 1)),
            }),
            Effect::ToughnessEachOther(_) => {
                return self.err("`each deal toughness damage to the other` takes `those targets`");
            }
            Effect::Bite { source, to, twice } => out.push(CoreEffect::Bite {
                source: r(*source),
                to: r(*to),
                twice: *twice,
            }),
            Effect::CreateEmblem { emblem, who } => {
                let Some(emblem_ref) = self.pool.lookup(emblem) else {
                    return self.err(format!("unknown emblem \"{emblem}\""));
                };
                out.push(CoreEffect::CreateEmblem {
                    emblem: emblem_ref,
                    who: who.map(r),
                });
            }
            Effect::Animate {
                to,
                types,
                subtypes,
                pt,
                base: _,
                colors,
                keywords,
                indefinite,
                loses_abilities,
                in_addition,
                ability,
                supertype,
                name,
                ..
            } => {
                let subtypes = self.subtypes(subtypes);
                let name = name.as_deref().map(|n| self.pool.name_id(n));
                // "Gideon becomes a 5/5 Human Soldier creature ... that's
                // still a planeswalker" (CR 205.1b): printed so by
                // `render`, the planeswalker type stays.
                let still_planeswalker = self
                    .card
                    .types
                    .contains(&antikythera_core::card::CardType::Planeswalker)
                    && matches!(to, Recipient::Source | Recipient::SourceNamed)
                    && types.contains(&antikythera_core::card::CardType::Creature)
                    && !*in_addition
                    && ability.is_none()
                    // "Sarkhan becomes a legendary 4/4 red Dragon creature
                    // ..." (Sarkhan, the Dragonspeaker): no longer a
                    // planeswalker (CR 205.1a).
                    && supertype.is_none();
                // Its planeswalker types stay with the card type (CR
                // 205.1b): Gideon is still a Gideon (Gideon's Defeat).
                let subtypes = if still_planeswalker
                    && !self
                        .card
                        .types
                        .contains(&antikythera_core::card::CardType::Creature)
                {
                    let own = self.card.subtypes.clone();
                    let own = self.subtypes(&own);
                    subtypes.iter().chain(own.iter()).copied().collect()
                } else {
                    subtypes
                };
                out.push(CoreEffect::Animate {
                    to: r(*to),
                    types: TypeSet::of(
                        types.iter().copied().chain(
                            still_planeswalker
                                .then_some(antikythera_core::card::CardType::Planeswalker),
                        ),
                    ),
                    subtypes,
                    pt: *pt,
                    colors: (!colors.is_empty()).then(|| ColorSet::of(colors.iter().copied())),
                    keywords: KeywordSet::of(keywords.iter().copied()),
                    indefinite: *indefinite,
                    loses_abilities: *loses_abilities,
                    in_addition: *in_addition,
                    supertype: *supertype,
                    name,
                    size: None,
                });
                // "becomes a 2/4 Wizard creature with \"...\"": the
                // ability for as long as the animation lasts (layer 6).
                if let Some(a) = ability {
                    let def = self.granted_ability(a)?;
                    let id = self.pool.register_ability(def);
                    let grant = CoreEffect::GrantAbility {
                        ability: id,
                        to: r(*to),
                    };
                    out.push(if *indefinite {
                        CoreEffect::Lasting {
                            lasting: antikythera_core::card::Lasting::Forever,
                            effects: vec![grant],
                        }
                    } else {
                        grant
                    });
                }
            }
            Effect::BecomeColor {
                to,
                colors,
                indefinite,
                in_addition,
            } => out.push(CoreEffect::BecomeColor {
                to: r(*to),
                colors: ColorSet::of(colors.iter().copied()),
                indefinite: *indefinite,
                in_addition: *in_addition,
            }),
            Effect::BecomeLandType {
                to,
                land,
                indefinite,
            } => out.push(CoreEffect::BecomeLandType {
                to: r(*to),
                land: *land,
                indefinite: *indefinite,
            }),
            Effect::Choose(kind) => {
                let kind = self.choice_kind(kind);
                out.push(CoreEffect::Choose(kind));
            }
            Effect::FromOutside {
                reveal,
                keep,
                legendary_creature,
                library,
            } => out.push(CoreEffect::FromOutside {
                reveal: *reveal,
                keep: *keep,
                legendary_creature: *legendary_creature,
                library: *library,
            }),
            Effect::WishCard { filter, exile, top } => {
                let filter = filter.as_ref().map(|f| Box::new(self.filter(f)));
                out.push(CoreEffect::WishCard {
                    filter,
                    exile: *exile,
                    top: *top,
                });
            }
            Effect::ChooseKept(kind) | Effect::ChooseSecretly(kind) => {
                let kind = self.choice_kind(kind);
                out.push(CoreEffect::ChooseKept(kind));
            }
            Effect::BecomeChosen {
                to,
                color,
                indefinite,
            } => out.push(CoreEffect::BecomeChosen {
                to: r(*to),
                color: *color,
                indefinite: *indefinite,
            }),
            // Hexproof from the color chosen as it resolves, and "can't be
            // blocked by creatures of that color", each one of five
            // abilities granted until end of turn.
            Effect::HexproofFromChosenColor { to, unblockable } => {
                let abilities = antikythera_core::mana::Color::ALL.map(|c| {
                    self.pool.register_ability(AbilityDef::HexproofFrom(
                        antikythera_core::card::ObjFilter {
                            colors: Some(antikythera_core::mana::ColorSet::of([c])),
                            ..antikythera_core::card::ObjFilter::default()
                        },
                    ))
                });
                out.push(CoreEffect::HexproofFromChosen {
                    to: r(*to),
                    abilities,
                });
                if *unblockable {
                    let abilities = antikythera_core::mana::Color::ALL.map(|c| {
                        self.pool.register_ability(AbilityDef::BlockRule(
                            antikythera_core::card::BlockRule::NotBy(
                                antikythera_core::card::ObjFilter {
                                    colors: Some(antikythera_core::mana::ColorSet::of([c])),
                                    types: antikythera_core::card::TypeSet::of([
                                        antikythera_core::card::CardType::Creature,
                                    ]),
                                    ..antikythera_core::card::ObjFilter::default()
                                },
                            ),
                        ))
                    });
                    out.push(CoreEffect::HexproofFromChosen {
                        to: r(*to),
                        abilities,
                    });
                }
            }
            Effect::ProtectionFromChosen { to } => {
                out.push(CoreEffect::ProtectionFromChosen { to: r(*to) });
            }
            Effect::ProtectionOfControllersChoice { to } => {
                out.push(CoreEffect::ProtectionOfControllersChoice { to: r(*to) });
            }
            // "gains protection from the card type of your choice": a
            // protection ability for each card type, one granted.
            Effect::OfChoice {
                to,
                kind: ChoiceKind::CardType { .. },
                protection: true,
                ..
            } => {
                use antikythera_core::card::CardType as T;
                let abilities = [
                    T::Artifact,
                    T::Battle,
                    T::Creature,
                    T::Enchantment,
                    T::Instant,
                    T::Kindred,
                    T::Land,
                    T::Planeswalker,
                    T::Sorcery,
                ]
                .map(|t| {
                    self.pool.register_ability(AbilityDef::Protection(
                        antikythera_core::card::ObjFilter {
                            types: antikythera_core::card::TypeSet::of([t]),
                            ..antikythera_core::card::ObjFilter::default()
                        },
                    ))
                });
                out.push(CoreEffect::ProtectionFromTypeOfChoice {
                    to: r(*to),
                    abilities,
                });
            }
            Effect::OfChoice {
                to,
                kind,
                protection,
                in_addition,
            } => {
                let kind = self.choice_kind(kind);
                out.push(CoreEffect::OfChoice {
                    to: r(*to),
                    kind,
                    protection: *protection,
                    in_addition: *in_addition,
                });
            }
            // "You may put that card onto the battlefield if it's a
            // permanent card ..." (Matter Reshaper): the condition holds
            // the choice, so an `otherwise` after it follows the condition.
            Effect::YouMay(inner)
                if matches!(inner.as_slice(), [s] if matches!(
                    s.effects.as_slice(),
                    [Effect::IfCard { after: true, .. }]
                )) =>
            {
                let Effect::IfCard {
                    filter,
                    negated,
                    then,
                    ..
                } = &inner[0].effects[0]
                else {
                    unreachable!("matched above")
                };
                let then = self.sentences(&[Sentence::new(vec![Effect::YouMay(then.clone())])])?;
                out.push(CoreEffect::IfCard {
                    filter: self.filter(filter),
                    negated: *negated,
                    shares_type: false,
                    revealed: false,
                    then,
                });
            }
            Effect::YouMay(inner) => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::YouMay(effects));
            }
            Effect::PlayerMay {
                who,
                inner,
                have_you,
            } => {
                // "Each player may shuffle ..., then each player who does
                // draws seven cards." (Turtles in Time): what each player
                // who does does comes after everyone has decided.
                let after = |e: &Effect| {
                    matches!(
                        e,
                        Effect::DrawCards {
                            who: Some(Recipient::Declined(d)),
                            ..
                        } if d.tense == crate::ast::DeclinedTense::Does
                    )
                };
                let split = match inner.as_slice() {
                    [s] => s.effects.iter().position(after),
                    _ => None,
                };
                let (mine, rest) = match split {
                    Some(at) => {
                        let mut before = inner[0].clone();
                        let later = before.effects.split_off(at);
                        let mut then = inner[0].clone();
                        then.effects = later;
                        (vec![before], Some(then))
                    }
                    None => (inner.clone(), None),
                };
                let effects = self.sentences(&mine)?;
                out.push(CoreEffect::PlayerMay {
                    who: r(*who),
                    effects,
                    have_you: *have_you,
                });
                if let Some(rest) = rest {
                    out.extend(self.sentences(std::slice::from_ref(&rest))?);
                }
            }
            Effect::PlayerDoes { who, inner } => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::PlayerDoes {
                    who: r(*who),
                    effects,
                });
            }
            Effect::UnlessAnyPlayer { act, effect } => {
                let mut acts = Vec::new();
                self.effect(act, &mut acts)?;
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                out.push(CoreEffect::AnyPlayerMay {
                    opponents: false,
                    effects: acts,
                    have_you: false,
                });
                out.push(CoreEffect::Otherwise(effects));
            }
            Effect::UnlessPlayer { who, act, effect } => {
                let mut acts = Vec::new();
                self.effect(act, &mut acts)?;
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                out.push(CoreEffect::PlayerMay {
                    who: r(*who),
                    effects: acts,
                    have_you: false,
                });
                out.push(CoreEffect::Otherwise(effects));
            }
            Effect::AnyPlayerMay {
                opponents,
                inner,
                have_you,
                ..
            } => {
                // The acting player is "you" inside: "they control" there
                // is another player's and finds nothing (w28-wording-04,
                // Reservoir Kraken writes `you control`).
                if format!("{inner:?}").contains("they_control: true") {
                    return self.err(
                        "`any player may` / `any opponent may`: the acting player is `you` there; write `you control`, not `they control`",
                    );
                }
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::AnyPlayerMay {
                    opponents: *opponents,
                    effects,
                    have_you: *have_you,
                });
            }
            Effect::IfTarget(n, f, inner, check) => {
                let then = self.sentences(inner)?;
                out.push(CoreEffect::IfTarget {
                    n: if *n == crate::ast::IT_TRIGGER {
                        antikythera_core::card::IF_TRIGGER_OBJ
                    } else {
                        u8::try_from(*n).unwrap_or(u8::MAX)
                    },
                    filter: Box::new(self.filter(f)),
                    then,
                    negated: check.negated,
                    // "If that creature had a +1/+1 counter on it": as it
                    // last existed (CR 608.2h).
                    last_known: matches!(
                        check.tense,
                        crate::ast::TargetTense::Had | crate::ast::TargetTense::ThatHad
                    ) && f.status.counter.is_some(),
                });
            }
            Effect::KeepRedManaThisTurn => out.push(CoreEffect::KeepRedManaThisTurn),
            Effect::KeepMana(inner) => {
                let effects = self.sentences(inner)?;
                // Restricted mana added inside is kept too
                // (`RestrictedMana::turn`; Karn, Legacy Reforged).
                out.push(CoreEffect::KeepMana(effects));
            }
            Effect::SpendRider {
                inner,
                spells,
                then,
                ..
            } => {
                let effects = self.sentences(inner)?;
                if !effects.iter().any(CoreEffect::adds_mana) {
                    return self.err("`spent on ...` follows an effect that adds mana");
                }
                let then = self.sentences(then)?;
                // "it" in the rider means the spell: an effect that lasts
                // on the spell would end as it becomes a permanent, a new
                // object (CR 400.7). Only a copy of the spell or a keyword
                // grant may name it.
                // `it` there compiles to the source (the mana ability's
                // permanent), which is wrong too: refused with it.
                if then.iter().any(|e| {
                    let text = format!("{e:?}");
                    // A keyword given until end of turn is carried to
                    // the permanent the spell becomes
                    // (`GameState::spell_grants`: Generator Servant).
                    !matches!(
                        e,
                        CoreEffect::CopySpell
                            | CoreEffect::CopySpells { .. }
                            | CoreEffect::Grant { .. }
                            // "that creature enters with an additional
                            // +1/+1 counter on it" (Guildmages' Forum).
                            | CoreEffect::SpellEntersWith {
                                what: antikythera_core::card::Recipient::TriggeringObject,
                                ..
                            }
                    ) && (text.contains("TriggeringObject") || text.contains("Source"))
                }) {
                    return self.err(
                        "`spent on ...`: \"it\" is the spell, and an effect on it would end as it resolves",
                    );
                }
                let spells = Box::new(self.filter(spells));
                let ability = self
                    .pool
                    .register_ability(AbilityDef::Triggered(TriggeredAbility {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: antikythera_core::card::TriggerSpec::Reflexive,
                        condition: None,
                        targets: Vec::new(),
                        effects: then,
                    }));
                out.push(CoreEffect::SpendRider {
                    effects,
                    spells,
                    ability,
                });
            }
            Effect::SpendOnly { inner, restriction } => {
                let effects = self.sentences(inner)?;
                if !effects.iter().any(CoreEffect::adds_mana) {
                    return self.err("`only to ...` follows an effect that adds mana");
                }
                out.push(CoreEffect::SpendOnly {
                    effects,
                    restriction: Box::new(self.mana_restriction(restriction)),
                });
            }
            Effect::IfKicked(inner) => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::IfKicked(effects));
            }
            // "unless": nothing if the condition holds, otherwise the
            // effects.
            Effect::IfCondition(cond, inner, crate::ast::IfWording::Unless) => {
                let effects = self.sentences(inner)?;
                let c = self.static_cond(cond);
                let i = self.pool.intern_condition(c);
                out.push(CoreEffect::IfCondition(i, Vec::new()));
                out.push(CoreEffect::Otherwise(effects));
            }
            Effect::EachPutsFromGraveyard { who, filter, count } => {
                out.push(CoreEffect::EachPutsFromGraveyard {
                    who: r(*who),
                    count: *count,
                    filter: self.filter(filter),
                });
            }
            Effect::ForEachMovedController {
                verb,
                filter,
                inner,
            } => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::ForEachMovedController {
                    verb: *verb,
                    filter: self.filter(filter),
                    effects,
                });
            }
            Effect::ForEachTargetController(inner) => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::ForEachTargetController(effects));
            }
            Effect::RepeatEach { times, inner } => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::RepeatEach {
                    times: *times,
                    effects,
                });
            }
            Effect::ForEachCouldnt { inner, .. } | Effect::IfTheyCant(inner, _) => {
                let effects = self.sentences(inner)?;
                out.push(CoreEffect::ForEachCouldnt(effects));
            }
            // "you may return that card to the battlefield at the
            // beginning of the next end step if Shirei is still on the
            // battlefield": judged as the delayed trigger resolves, so the
            // condition goes inside it.
            Effect::IfCondition(cond @ crate::ast::StaticCond::StillOnBattlefield, inner, w)
                if matches!(
                    inner.as_slice(),
                    [s] if matches!(
                        s.effects.as_slice(),
                        [Effect::Delayed {
                            trigger_first: false,
                            ..
                        }]
                    )
                ) =>
            {
                let mut d = inner[0].effects[0].clone();
                if let Effect::Delayed { effects, .. } = &mut d {
                    let body = std::mem::take(effects);
                    *effects = vec![crate::ast::Sentence::new(vec![Effect::IfCondition(
                        cond.clone(),
                        body,
                        *w,
                    )])];
                }
                self.effect(&d, out)?;
            }
            Effect::IfCondition(cond, inner, _) => {
                let effects = self.sentences(inner)?;
                let c = self.static_cond(cond);
                let i = self.pool.intern_condition(c);
                out.push(CoreEffect::IfCondition(i, effects));
            }
            // "The same is true for first strike and trample.": the grant
            // and its condition once for each keyword.
            Effect::SameFor { base, keywords, .. } => {
                let Some(first) = same_for_keyword(base) else {
                    return self.err(
                        "`same for` follows `<grant of one keyword> if you control <filter with \
                         that keyword>`",
                    );
                };
                self.effect_match(base, out, r)?;
                for k in keywords {
                    let e = same_for_swap(base, first, *k);
                    self.effect_match(&e, out, r)?;
                }
            }
            Effect::WhenYouDo {
                targets,
                effects,
                discarded,
                when,
                ..
            } => {
                // "When you do, if it has four or more quest counters on
                // it, put a +1/+1 counter on target creature you control.
                // It gains trample until end of turn." (Earthbender
                // Ascension): an intervening "if" right after the trigger
                // condition covers the whole ability (CR 603.4), not only
                // its first sentence.
                let folded;
                let effects = match effects.split_first() {
                    Some((first, rest)) if !rest.is_empty() => match first.effects.as_slice() {
                        [Effect::IfCondition(c, inner, crate::ast::IfWording::Lead)] => {
                            let mut all = inner.clone();
                            all.extend_from_slice(rest);
                            let mut s = first.clone();
                            s.effects = vec![Effect::IfCondition(
                                c.clone(),
                                all,
                                crate::ast::IfWording::Lead,
                            )];
                            folded = vec![s];
                            &folded
                        }
                        _ => effects,
                    },
                    _ => effects,
                };
                // That "if" is checked as the ability would trigger too:
                // with it false there is no ability and no target (CR
                // 603.4, 603.12).
                let lead = match effects.as_slice() {
                    [s] => match s.effects.as_slice() {
                        [Effect::IfCondition(c, _, crate::ast::IfWording::Lead)] => Some(c.clone()),
                        _ => None,
                    },
                    _ => None,
                };
                // "then up to that many target lands you control become
                // ...": a variable group among the reflexive ability's own
                // targets is all of them.
                let outer_many = self.many;
                if let Some(m) = targets
                    .iter()
                    .position(|t| matches!(t, Target::Many { .. }))
                {
                    self.many = Some(m);
                }
                // Its own targets aren't the enclosing ability's: a group
                // the enclosing ability moved last ("attach any number of
                // target Equipment you control to target creature you
                // control. When one or more Equipment become attached ...,
                // ... to up to one target creature", Thorin) doesn't move
                // them.
                let outer_tmap = self.tmap;
                if self.tmap.group.is_some() {
                    self.tmap.group = None;
                    self.tmap.ups = 0;
                    if !targets.iter().any(|t| matches!(t, Target::Many { .. })) {
                        self.many = None;
                    }
                }
                let effects = self.sentences(effects);
                self.tmap = outer_tmap;
                self.many = outer_many;
                let effects = effects?;
                // "When you do, Hankyu deals ...": the granter carries over
                // to the reflexive ability (`CardPool::register`).
                if !self.granting && effects.iter().any(CoreEffect::names_granter) {
                    return self
                        .err("`granter` only in a quoted ability of `static enchanted: ...`");
                }
                let targets = self.nested(|c| c.targets(targets, &[]));
                let id = self
                    .pool
                    .register_ability(AbilityDef::Triggered(TriggeredAbility {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: TriggerSpec::Reflexive,
                        condition: None,
                        targets,
                        effects,
                    }));
                // "When you discard a nonland card this way": it triggers
                // only if one was (CR 603.12, 608.2c).
                if let Some(f) = discarded {
                    out.push(CoreEffect::IfThisWay {
                        cond: antikythera_core::card::ThisWayCond {
                            verb: antikythera_core::card::ThisWay::Discarded,
                            filter: Some(Box::new(self.filter(f))),
                            negated: false,
                            by_you: true,
                            at_least: 0,
                            shared_type: false,
                            shared_color: false,
                        },
                        then: vec![CoreEffect::Reflexive(id)],
                    });
                } else if let Some(c) = when {
                    // "When you search your library this way, ...": it
                    // triggers only if the check holds (CR 603.12).
                    let cond = self.this_way_cond(c);
                    out.push(CoreEffect::IfThisWay {
                        cond,
                        then: vec![CoreEffect::Reflexive(id)],
                    });
                } else if matches!(
                    out.last(),
                    Some(CoreEffect::ChooseAct {
                        act: antikythera_core::card::ChooseAct::Tap,
                        ..
                    })
                ) && format!("{:?}", self.pool.ability(id)).contains("ThatMuch")
                {
                    // "Tap any number of untapped artifacts you control.
                    // When you do, this Saga deals that much damage ..."
                    // (Yotia Declares War): "that much" is the number
                    // tapped, fixed as the reflexive ability triggers.
                    let i = self.counts_len
                        + self
                            .delayed_counts
                            .iter()
                            .filter(|(i, _)| *i >= self.counts_len)
                            .count();
                    self.delayed_counts.push((
                        i,
                        antikythera_core::card::CountExpr::ThisWay(
                            antikythera_core::card::ThisWay::Tapped,
                            None,
                        ),
                    ));
                    let Ok(n) = u8::try_from(i) else {
                        return self.err("too many counts");
                    };
                    out.push(CoreEffect::FixAmount {
                        n: Num::Count(n),
                        then: vec![CoreEffect::Reflexive(id)],
                    });
                } else if let Some(c) = lead {
                    let c = self.static_cond(&c);
                    let i = self.pool.intern_condition(c);
                    out.push(CoreEffect::IfCondition(i, vec![CoreEffect::Reflexive(id)]));
                } else {
                    out.push(CoreEffect::Reflexive(id));
                }
            }
            Effect::IfYouDoOr(cond, inner) => {
                let effects = self.sentences(inner)?;
                let c = self.static_cond(cond);
                let i = self.pool.intern_condition(c);
                out.push(CoreEffect::IfYouDoOr(i, effects));
            }
            Effect::IfYouDo(inner) => {
                let mut effects = self.sentences(inner)?;
                // "you may draw cards equal to its power. If you do,
                // discard that many cards." (Horrid Shadowspinner): "that
                // many" is the number drawn, not the triggering event's
                // amount.
                if let Some(CoreEffect::YouMay(may)) = out.last()
                    && let [CoreEffect::DrawCards { count, .. }] = may.as_slice()
                {
                    for e in &mut effects {
                        if let CoreEffect::Discard {
                            count: c @ Num::ThatMuch,
                            ..
                        } = e
                        {
                            *c = *count;
                        }
                    }
                }
                out.push(CoreEffect::IfYouDo(effects));
            }
            // "If an instant card or a card with flash is exiled this way,
            // they lose 1 life. Otherwise, you lose 1 life." (Check for
            // Traps; CR 608.2c): the same check, negated.
            Effect::Otherwise(inner)
                if matches!(out.last(), Some(CoreEffect::IfThisWay { cond, .. })
                    if cond.verb != antikythera_core::card::ThisWay::Revealed) =>
            {
                let effects = self.sentences(inner)?;
                let Some(CoreEffect::IfThisWay { cond, .. }) = out.last() else {
                    unreachable!("matched above");
                };
                let mut cond = cond.clone();
                cond.negated = !cond.negated;
                out.push(CoreEffect::IfThisWay {
                    cond,
                    then: effects,
                });
            }
            Effect::Otherwise(inner) => {
                if !matches!(
                    out.last(),
                    // "You may tap two untapped creatures ... . If you do,
                    // draw a card. Otherwise, sacrifice this enchantment."
                    // (CR 608.2c): the optional action wasn't taken.
                    Some(
                        CoreEffect::IfCondition(..)
                            // "If this spell was kicked, ... Otherwise, ..."
                            // (Sheoldred's Restoration).
                            | CoreEffect::IfKicked(..)
                            | CoreEffect::IfTarget { .. }
                            | CoreEffect::IfAny { .. }
                            | CoreEffect::Clash { .. }
                            | CoreEffect::IfCard { .. }
                            | CoreEffect::IfYouDo(..)
                            // "If a land was destroyed this way, ...
                            // Otherwise, ..." (Dire-Strain Rampage).
                            | CoreEffect::IfThisWay { .. }
                            // "If no one does, ..." (Book Burning).
                            | CoreEffect::AnyPlayerMay { .. }
                            // "You may choose a nonland card from it. If
                            // you do, they discard it. Otherwise, ..."
                            // (Binding Negotiation): none was chosen.
                            | CoreEffect::DiscardChosen {
                                optional: true,
                                ..
                            }
                    )
                ) {
                    return self.err("`otherwise` needs a conditional sentence before it");
                }
                let mut effects = self.sentences(inner)?;
                // "You lose life equal to that card's mana value if this
                // creature isn't saddled. Otherwise, each opponent loses
                // that much life." (Caustic Bronco): "that much" is the
                // amount of the sentence before, not the event's.
                // "If this spell was kicked, you gain life equal to that
                // card's mana value. Otherwise, you lose that much life."
                // (Sheoldred's Restoration) likewise.
                if let Some(CoreEffect::IfKicked(then)) = out.last()
                    && let [CoreEffect::GainLife { amount, .. }] = then.as_slice()
                {
                    for e in &mut effects {
                        if let CoreEffect::LoseLife {
                            amount: a @ Num::ThatMuch,
                            ..
                        } = e
                        {
                            *a = *amount;
                        }
                    }
                }
                if let Some(CoreEffect::IfCondition(_, then)) = out.last()
                    && let [CoreEffect::LoseLife { amount, .. }] = then.as_slice()
                {
                    for e in &mut effects {
                        if let CoreEffect::LoseLife {
                            amount: a @ Num::ThatMuch,
                            ..
                        } = e
                        {
                            *a = *amount;
                        }
                    }
                }
                out.push(CoreEffect::Otherwise(effects));
            }
            Effect::Instead { .. } => {
                return self.err("`instead` is a sentence of its own, after the one it replaces");
            }
            Effect::Waterbend(cost) => out.push(CoreEffect::Waterbend(cost.clone())),
            Effect::Pay {
                mana,
                life,
                any_times,
                life_count,
                max_times,
            } => out.push(CoreEffect::Pay {
                mana: mana.clone(),
                life: *life,
                any_times: *any_times,
                life_count: *life_count,
                max_times: *max_times,
            }),
            Effect::UnlessYou { act, effect } => {
                let mut acts = Vec::new();
                self.effect(act, &mut acts)?;
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                out.push(CoreEffect::UnlessYou { act: acts, effects });
            }
            Effect::MayOr { who, sacrifice, .. } => out.push(CoreEffect::MayOr {
                who: r(*who),
                sacrifice: Some(self.filter(sacrifice)),
                discard: true,
            }),
            Effect::UnlessSacrifices {
                payer,
                filter,
                or_discard,
                or_life,
                effect,
                ..
            } => {
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                out.push(CoreEffect::UnlessSacrifices {
                    payer: r(*payer),
                    filter: self.filter(filter),
                    or_discard: *or_discard,
                    or_life: *or_life,
                    effects,
                });
            }
            Effect::UnlessPaysCost {
                payer,
                alts,
                effect,
            } => {
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                let alts = alts
                    .iter()
                    .map(|a| antikythera_core::card::UnlessCost {
                        cost: self.cost(&a.cost),
                        life_count: a.life,
                        poison: a.poison,
                    })
                    .collect();
                out.push(CoreEffect::UnlessPaysCost {
                    payer: r(*payer),
                    alts,
                    effects,
                });
            }
            // "unless you pay {E}" (CR 107.14): a cost of any kind.
            Effect::UnlessPays {
                payer,
                mana,
                energy,
                effect,
                ..
            } if *energy > 0 => {
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                out.push(CoreEffect::UnlessPaysCost {
                    payer: r(*payer),
                    alts: vec![antikythera_core::card::UnlessCost {
                        cost: CoreCost {
                            mana: mana.clone(),
                            energy: *energy,
                            ..CoreCost::default()
                        },
                        life_count: None,
                        poison: 0,
                    }],
                    effects,
                });
            }
            Effect::UnlessPays {
                payer,
                mana,
                life,
                discard,
                waterbend,
                discard_random,
                both,
                x,
                effect,
                ..
            } => {
                let mut effects = Vec::new();
                self.effect(effect, &mut effects)?;
                let e = CoreEffect::UnlessPays {
                    payer: r(*payer),
                    mana: mana.clone(),
                    life: *life,
                    discard: *discard,
                    waterbend: *waterbend,
                    discard_random: *discard_random,
                    both: *both,
                    effects,
                };
                // "unless you pay {1} for each other creature you
                // control": X fixed as it resolves.
                if *x == Num::X {
                    out.push(e);
                } else {
                    out.push(CoreEffect::WithX {
                        n: *x,
                        then: vec![e],
                    });
                }
            }
            Effect::SetBasePtVar { to, n } => {
                out.push(CoreEffect::SetBasePtVar { to: r(*to), n: *n });
            }
            // "becomes an X/X Elemental creature": the size is the
            // animation's own (one effect, one timestamp).
            Effect::AnimateBase {
                animate,
                n,
                xx: true,
            } => {
                let at = out.len();
                self.effect(animate, out)?;
                match out.get_mut(at) {
                    Some(CoreEffect::Animate { size, pt: None, .. }) => *size = Some(*n),
                    _ => return self.err("`size <amount>` follows a `becomes` with no P/T"),
                }
            }
            Effect::AnimateBase { animate, n, .. } => {
                self.effect(animate, out)?;
                let to = match animate.as_ref() {
                    Effect::Animate { to, .. } => *to,
                    _ => return self.err("`base <amount>` follows a `becomes`"),
                };
                out.push(CoreEffect::SetBasePtVar { to: r(to), n: *n });
            }
            // Both from the toughness's amount, then the power from its
            // own (a later timestamp in layer 7b, CR 613.7).
            Effect::BasePtBecome {
                to,
                power,
                toughness,
            } => {
                out.push(CoreEffect::SetBasePtVar {
                    to: r(*to),
                    n: toughness.unwrap_or(*power),
                });
                if let Some(t) = toughness
                    && t != power
                {
                    out.push(CoreEffect::SetBasePower {
                        to: r(*to),
                        n: *power,
                    });
                }
            }
            Effect::AnimateNoLonger { animate, subtype } => {
                self.effect(animate, out)?;
                let Effect::Animate { to, .. } = animate.as_ref() else {
                    return self.err("`no longer <subtype>` follows a `becomes`");
                };
                let subtype = self.pool.subtype(subtype);
                out.push(CoreEffect::LoseSubtype {
                    to: r(*to),
                    subtype,
                });
            }
            Effect::SetBaseToughness { to, n } => {
                out.push(CoreEffect::SetBaseToughness { to: r(*to), n: *n });
            }
            Effect::SetBasePower { to, n, .. } => {
                out.push(CoreEffect::SetBasePower { to: r(*to), n: *n });
            }
            Effect::SetBasePt {
                to,
                power,
                toughness,
            } => out.push(CoreEffect::SetBasePt {
                to: r(*to),
                power: *power,
                toughness: *toughness,
            }),
            Effect::Delayed {
                about,
                trigger,
                effects,
                this_turn,
                own_targets,
                dies_word,
                ..
            } => {
                // CR 603.7c: a delayed trigger triggers only once unless it
                // has a duration. One printed "Whenever ..." without "this
                // turn" or "until end of turn" would read as recurring and
                // fire once.
                if !*this_turn
                    && !matches!(trigger, Trigger::Next(_))
                    && !crate::format::natural_when(trigger)
                {
                    return self.err(
                        "a delayed `whenever` trigger needs a duration (`... this turn`, `until end of turn, ...`)",
                    );
                }
                // "Exile those tokens when Mysterio leaves the battlefield"
                // about the tokens watches the source leave (the engine's
                // delayed leave triggers); dying has no such form. Only
                // "... this turn" names the object it is about ("When that
                // creature dies this turn").
                let this_obj = |t: &Trigger| matches!(t, Trigger::Dies(TriggerObj::This));
                if !*this_turn
                    && *dies_word != crate::ast::DiesWord::About
                    && !matches!(about, Recipient::Source)
                    && (this_obj(trigger) || matches!(trigger, Trigger::When(t) if this_obj(t)))
                {
                    return self.err(
                        "a delayed trigger about another object can't watch `this` leave or die",
                    );
                }
                // Inside the delayed ability "that creature" is the
                // object it is about.
                let outer = self.tmap;
                self.tmap.put_creature = false;
                self.tmap.spell = false;
                let outer_targets = std::mem::take(&mut self.delayed_targets);
                self.tmap.delayed_about = match about {
                    _ if own_targets.is_some() => None,
                    Recipient::Target(n) => Some(*n),
                    _ => Some(usize::MAX),
                };
                if let Some(about) = self.tmap.delayed_about {
                    self.delayed_target_counts(effects, about)?;
                }
                // Its own targets, numbered from 0 among its own.
                if let Some((start, _)) = own_targets {
                    let own = self.own_targets.take().filter(|(at, _)| at == start);
                    let Some((at, specs)) = own else {
                        return self.err(
                            "a delayed trigger's own targets must be the ability's last targets",
                        );
                    };
                    self.delayed_targets = specs;
                    self.tmap.shift = at;
                    self.tmap.group = None;
                }
                let effects = self.nested(|c| c.sentences(effects));
                self.tmap = outer;
                let own_targets = std::mem::replace(&mut self.delayed_targets, outer_targets);
                let effects = effects?;
                // "where X is that spell's mana value" about another of the
                // creating ability's targets: the delayed ability has none
                // to read (it would be 0).
                if own_targets.is_empty() {
                    let dbg = format!("{effects:?}");
                    if dbg.contains("TargetStat") || dbg.contains("TargetManaValue") {
                        return self.err(
                            "a delayed ability reads a target's power, toughness, or mana value only of the target it is about (`delayed target 1: ... mana value of that target 1`)",
                        );
                    }
                    // "Choose target creature an opponent controls.
                    // Whenever you attack this turn, Jaya deals damage ...
                    // to that creature.": the delayed ability has no
                    // targets, so a creating ability's target names
                    // nothing there.
                    let b = dbg.as_bytes();
                    if dbg
                        .match_indices("Target(")
                        .any(|(at, _)| at == 0 || !b[at - 1].is_ascii_alphanumeric())
                    {
                        return self.err(
                            "a delayed ability can't act on a target of the ability that created it (it has no targets of its own)",
                        );
                    }
                }
                // A delayed triggered mana ability ("Until end of turn,
                // whenever a player taps an Island for mana, that player
                // adds an additional {U}.", CR 605.1b, 603.7c): it adds
                // mana only, and lasts the turn.
                if matches!(trigger, Trigger::When(t) | Trigger::Next(t)
                        if matches!(**t, Trigger::TappedForMana(..)))
                {
                    return self.err("a delayed triggered mana ability is `whenever ...`");
                }
                if let Trigger::TappedForMana(o, form) = trigger {
                    let TriggerObj::Filter(f) = o else {
                        return self.err("`is tapped for mana` needs a filter (`Island`)");
                    };
                    if !*this_turn
                        || !own_targets.is_empty()
                        || effects.is_empty()
                        || !effects.iter().all(CoreEffect::adds_mana)
                        || !matches!(about, Recipient::Source)
                    {
                        return self.err(
                            "a delayed triggered mana ability is `until end of turn, delayed this: whenever ... is tapped for mana, add ...`",
                        );
                    }
                    let what = self.filter(f);
                    let id = self.pool.register_ability(AbilityDef::ManaTrigger {
                        what,
                        effects,
                        form: *form,
                    });
                    out.push(CoreEffect::Delayed {
                        ability: id,
                        about: r(*about),
                        this_turn: true,
                        watch_source: false,
                    });
                    return Ok(());
                }
                let trigger_ast = trigger;
                let trigger = self.trigger(trigger);
                // "When Merieke Ri Berit leaves the battlefield or becomes
                // untapped": either event of the source.
                let trigger = if *dies_word == crate::ast::DiesWord::SourceOrUntapped {
                    TriggerSpec::Either(Box::new((
                        trigger,
                        TriggerSpec::BecomesUntapped(CoreTriggerObj::This),
                    )))
                } else {
                    trigger
                };
                // "at the beginning of your next main phase this turn"
                // (Conduit of Storms): once, and only this turn (CR 603.7c).
                let trigger = if *this_turn && matches!(trigger_ast, Trigger::NextMainPhase) {
                    TriggerSpec::Next(Box::new(trigger))
                } else {
                    trigger
                };
                // A delayed ability doesn't carry the granter.
                if format!("{effects:?}").contains("Granter") {
                    return self.err("`granter` isn't supported in a delayed ability");
                }
                // "add an amount of {C} equal to the amount of mana spent to
                // cast that spell at the beginning of your next main phase"
                // (Mana Sculpt): the amount is fixed as the delayed trigger
                // is created, about the creating ability's target (CR
                // 608.2h), and the delayed ability adds that much.
                let mut effects = effects;
                let mut fixed = None;
                for e in &mut effects {
                    if let CoreEffect::AddManaTimes { count, .. } = e
                        && let antikythera_core::card::Num::Count(i) = *count
                        && matches!(
                            self.card.counts.get(usize::from(i)).map(|c| &c.expr),
                            Some(crate::ast::CountExpr::ManaSpentTarget(_))
                        )
                    {
                        fixed = Some(*count);
                        *count = antikythera_core::card::Num::ThatMuch;
                    }
                    // "At the beginning of the next upkeep, create a 4/4
                    // white Bird Soldier creature token with flying for each
                    // creature returned to your hand this way." (The Eagles
                    // Are Coming!): the creating resolution's count, fixed
                    // as the delayed trigger is created (CR 608.2c, 608.2h;
                    // the delayed ability has no "this way" of its own).
                    if let CoreEffect::CreateToken { count, .. } = e
                        && let antikythera_core::card::Num::Count(i) = *count
                        && fixed.is_none()
                        && matches!(
                            self.card.counts.get(usize::from(i)).map(|c| &c.expr),
                            Some(
                                crate::ast::CountExpr::ThisWay { .. }
                                    | crate::ast::CountExpr::CardsExiledThisWay(_)
                            )
                        )
                    {
                        fixed = Some(*count);
                        *count = antikythera_core::card::Num::ThatMuch;
                    }
                }
                if fixed.is_none()
                    && self.card.counts.iter().enumerate().any(|(i, c)| {
                        matches!(c.expr, crate::ast::CountExpr::ManaSpentTarget(_))
                            && format!("{effects:?}").contains(&format!("Count({i})"))
                    })
                {
                    return self.err(
                        "a delayed ability reads `mana spent target N` only as the amount it adds",
                    );
                }
                let id = self
                    .pool
                    .register_ability(AbilityDef::Triggered(TriggeredAbility {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger,
                        condition: None,
                        targets: own_targets,
                        effects,
                    }));
                // "Exile those tokens when Mysterio leaves the battlefield"
                // (no duration), "When this artifact leaves the battlefield
                // this turn, destroy that creature" (War Barge): about
                // another object, its event is the source leaving.
                let watch_source = !matches!(about, Recipient::Source)
                    && matches!(trigger_ast, Trigger::Leaves(crate::ast::TriggerObj::This))
                    && match dies_word {
                        crate::ast::DiesWord::Source | crate::ast::DiesWord::SourceOrUntapped => {
                            true
                        }
                        crate::ast::DiesWord::About => false,
                        _ => !*this_turn,
                    };
                let delayed = CoreEffect::Delayed {
                    ability: id,
                    about: r(*about),
                    this_turn: *this_turn,
                    watch_source,
                };
                out.push(match fixed {
                    Some(n) => CoreEffect::FixAmount {
                        n,
                        then: vec![delayed],
                    },
                    None => delayed,
                });
            }
            Effect::CreateReplacement(rep) if rep.cond.is_some() => {
                return self.err("a replacement an effect creates takes no `while`");
            }
            Effect::CreateReplacement(rep) => {
                // "Prevent all damage that sources of the color of your
                // choice would deal this turn": the color is chosen as the
                // effect is created (CR 608.2d), and the effect keeps it.
                let of_choice = |a: &Affects| match a {
                    Affects::Objects(f)
                    | Affects::YouAnd(f)
                    | Affects::YouAndOr(f)
                    | Affects::YouOr(f)
                    | Affects::OpponentsAnd(f)
                    | Affects::OtherThanTarget(f, _)
                    | Affects::Chosen(f) => f.chosen.and_then(crate::ast::OfChosen::implied),
                    _ => None,
                };
                let implied = match &rep.event {
                    crate::ast::Replaces::Damage { from, to, .. } => {
                        from.as_ref().and_then(of_choice).or_else(|| of_choice(to))
                    }
                    crate::ast::Replaces::DamageToAndBy { what, .. } => of_choice(what),
                    _ => None,
                };
                if let Some(k) = implied {
                    let k = self.choice_kind(&k);
                    out.push(CoreEffect::Choose(k));
                }
                let compiled = self.replacement(rep)?;
                out.push(CoreEffect::CreateReplacement(compiled));
            }
            Effect::CreateReplacementNext(rep) => {
                if rep.cond.is_some() || !rep.then.is_empty() {
                    return self.err("`replace next time` takes no `while` and no `{ ... }`");
                }
                let compiled = self.replacement(rep)?;
                out.push(CoreEffect::CreateReplacementNext(compiled));
            }
            Effect::Rule(k) => out.push(CoreEffect::Rule(*k)),
            Effect::DamageUnpreventable => out.push(CoreEffect::DamageUnpreventable),
            // "Excess damage is dealt to that creature's controller
            // instead." modifies the damage before it: set first, so an
            // ability (with no look-ahead as a spell has) applies it too
            // (Ravenous Tyrannosaurus).
            Effect::ExcessToController => out.insert(0, CoreEffect::ExcessToController),
            Effect::PlayerRule { who, kind } => out.push(CoreEffect::PlayerRule {
                who: r(*who),
                kind: *kind,
            }),
            Effect::OneMoreSpell => out.push(CoreEffect::OneMoreSpell),
            Effect::CastBan { who, filter, until } => {
                let spells = self.filter(filter);
                out.push(CoreEffect::CastBan {
                    who: r(*who),
                    spells,
                    until: *until,
                });
            }
            Effect::Proliferate { times, .. } => out.push(CoreEffect::Proliferate {
                times: times.unwrap_or(Num::N(1)),
            }),
            Effect::RingTempts => out.push(CoreEffect::RingTempts),
            Effect::BecomeMonarch => out.push(CoreEffect::BecomeMonarch {
                who: CoreRecipient::You,
            }),
            Effect::TakeInitiative => out.push(CoreEffect::TakeInitiative {
                who: CoreRecipient::You,
            }),
            Effect::Venture { undercity } => out.push(CoreEffect::Venture {
                undercity: *undercity,
            }),
            Effect::Explore { what, twice, times } => {
                out.push(CoreEffect::Explore {
                    what: r(*what),
                    times: times.unwrap_or(Num::N(1)),
                });
                if *twice {
                    out.push(CoreEffect::Explore {
                        what: r(*what),
                        times: Num::N(1),
                    });
                }
            }
            Effect::PhaseOut { what } => out.push(CoreEffect::PhaseOut { what: r(*what) }),
            Effect::NoPhaseIn { .. } => out.push(CoreEffect::NoPhaseIn),
            Effect::AddCounterByType {
                creature,
                other,
                to,
            } => out.push(CoreEffect::AddCounterByType {
                to: r(*to),
                creature: *creature,
                other: *other,
            }),
            Effect::Endure { what, count } => {
                // CR 701.63a: an N/N white Spirit; X/X is a 0/0 made that
                // size as it resolves.
                let n = match count {
                    Num::N(n) => *n,
                    _ => 0,
                };
                let key = format!("{n}/{n} white Spirit creature");
                let Some(token) = self.pool.lookup(&key) else {
                    return self.err(format!("unknown token \"{key}\""));
                };
                out.push(CoreEffect::Endure {
                    what: r(*what),
                    count: *count,
                    token,
                });
            }
            Effect::Amass { kind, count } => {
                // "Amass Zombies 2": a Zombie Army token.
                let key = format!("0/0 black {} Army creature", kind.trim_end_matches('s'));
                let Some(token) = self.pool.lookup(&key) else {
                    return self.err(format!("unknown token \"{key}\""));
                };
                out.push(CoreEffect::Amass {
                    count: *count,
                    token,
                });
            }
            Effect::CreatedAttack => out.push(CoreEffect::CreatedAttack),
            Effect::ReduceMaxHandSize(n) => out.push(CoreEffect::ReduceMaxHandSize { by: *n }),
            Effect::CreatedPt { power, toughness } => out.push(CoreEffect::CreatedPt {
                power: *power,
                toughness: *toughness,
            }),
            Effect::EmpowerJace { count } => {
                let Some(token) = self.pool.lookup(JACE_TOKEN) else {
                    return self.err(format!("unknown token \"{JACE_TOKEN}\""));
                };
                out.push(CoreEffect::EmpowerJace {
                    count: *count,
                    token,
                });
            }
            Effect::ClearEcho => out.push(CoreEffect::ClearEcho),
            Effect::Manifest => out.push(CoreEffect::Manifest),
            Effect::ManifestTop(n) => out.push(CoreEffect::ManifestTop(*n)),
            Effect::PlayOneExiledWith => out.push(CoreEffect::PlayOneExiledWith),
            Effect::ChooseLinked(f) => out.push(CoreEffect::ChooseLinked(self.filter(f))),
            Effect::ExileHandOrTarget { who, filter, or } => {
                let filter = filter.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::ExileHandOrTarget {
                    who: r(*who),
                    filter,
                    or: r(*or),
                });
            }
            Effect::ManifestDread => out.push(CoreEffect::ManifestDread),
            Effect::ManifestOneOfTopTwo => out.push(CoreEffect::ManifestOneOfTopTwo),
            Effect::ManifestDreadTimes(n) => {
                out.push(CoreEffect::ManifestDreadTimes { count: *n });
            }
            Effect::ManifestDreadBy { who } => {
                out.push(CoreEffect::ManifestDreadBy { who: r(*who) });
            }
            Effect::Behold { filter, n, hand } => {
                out.push(CoreEffect::Behold(Box::new(
                    antikythera_core::card::Behold {
                        filter: self.filter(filter),
                        n: *n,
                        exile: false,
                        hand: *hand,
                        x: false,
                        strongest: false,
                        warped: false,
                    },
                )));
            }
            Effect::ReduceSpeed { who } => out.push(CoreEffect::ReduceSpeed { who: r(*who) }),
            Effect::DreadCardToHand => out.push(CoreEffect::ReturnToHand {
                what: CoreRecipient::TriggeringObject,
            }),
            Effect::Blight(n) => out.push(CoreEffect::Blight(*n)),
            Effect::CollectEvidence(n) => out.push(CoreEffect::CollectEvidence(*n)),
            Effect::Forage => out.push(CoreEffect::Forage),
            Effect::BecomeAura => out.push(CoreEffect::BecomeAura),
            Effect::ManifestAttach => {
                out.push(CoreEffect::Manifest);
                out.push(CoreEffect::Attach {
                    what: CoreRecipient::Source,
                    to: CoreRecipient::CreatedObject,
                });
            }
            Effect::Adapt(n) => out.push(CoreEffect::Adapt(*n)),
            Effect::Bolster(n) => out.push(CoreEffect::Bolster(*n)),
            Effect::Monstrosity(n) => out.push(CoreEffect::Monstrosity(*n)),
            Effect::Suspect { what, on } => out.push(CoreEffect::Suspect {
                what: r(*what),
                on: *on,
            }),
            Effect::BlightBy { who, n } => out.push(CoreEffect::BlightBy {
                who: r(*who),
                n: *n,
            }),
            Effect::Firebend(n) => out.push(CoreEffect::Firebend(*n)),
            // A delayed ability's own target (CR 603.7): "target land you
            // control", chosen as it triggers.
            Effect::Earthbend {
                count,
                delayed: true,
                ..
            } => {
                let f = antikythera_core::card::ObjFilter {
                    types: TypeSet::of([antikythera_core::card::CardType::Land]),
                    ..antikythera_core::card::ObjFilter::default()
                }
                .who(antikythera_core::card::Who::You);
                let spec = TargetSpec::Filtered(self.pool.intern_filter(f));
                self.delayed_targets.push(spec);
                out.push(CoreEffect::Earthbend {
                    count: *count,
                    to: CoreRecipient::Target(self.delayed_targets.len() - 1),
                });
            }
            Effect::Earthbend { count, to, .. } => out.push(CoreEffect::Earthbend {
                count: *count,
                to: r(*to),
            }),
            Effect::Populate => out.push(CoreEffect::Populate),
            Effect::Repeat(_) => unreachable!("a repeat, by `effect`"),
            // Wrapped with what comes before by `sentences`.
            Effect::RepeatProcess { once, .. } => {
                out.push(CoreEffect::RepeatProcessAgain { once: *once });
            }
            Effect::Harness => out.push(CoreEffect::Harness),
            Effect::TurnFaceUpExiled => {
                out.push(CoreEffect::TurnFaceUp {
                    what: CoreRecipient::ExiledCard,
                });
                out.push(CoreEffect::IfCard {
                    filter: antikythera_core::card::ObjFilter {
                        types: TypeSet::of([antikythera_core::card::CardType::Creature]),
                        ..antikythera_core::card::ObjFilter::default()
                    },
                    negated: false,
                    shares_type: false,
                    revealed: false,
                    then: vec![CoreEffect::PutCard {
                        what: antikythera_core::card::CardSet::It,
                        to: antikythera_core::card::CardDest::Battlefield { tapped: false },
                        random: false,
                    }],
                });
            }
            Effect::ReturnThoseExiled => out.push(CoreEffect::ReturnToHand {
                what: CoreRecipient::ExiledCard,
            }),
            Effect::DigFaceDown { count, .. } => out.push(CoreEffect::Hideaway { count: *count }),
            Effect::EndTurn => out.push(CoreEffect::EndTurn),
            // CR 701.41a: one counter on each target.
            Effect::Support(to) => {
                for t in to {
                    out.push(CoreEffect::AddCounters {
                        kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                        count: Num::N(1),
                        to: r(*t),
                    });
                }
            }
            Effect::Recruit { .. } => {
                let Some(token) = self.pool.lookup(HUMAN_SOLDIER) else {
                    return self.err(format!("unknown token \"{HUMAN_SOLDIER}\""));
                };
                out.push(CoreEffect::Recruit { token });
            }
            Effect::Incubate { count, times, .. } => {
                let Some(token) = self.pool.lookup(INCUBATOR) else {
                    return self.err(format!("unknown token \"{INCUBATOR}\""));
                };
                out.push(CoreEffect::Incubate {
                    count: *count,
                    token,
                    times: *times,
                });
            }
            Effect::Discover(n) => out.push(CoreEffect::Discover(*n)),
            Effect::DiscoverAgain => out.push(CoreEffect::Discover(Num::ThatMuch)),
            Effect::Soulbond { triggering } => {
                out.push(CoreEffect::Soulbond {
                    triggering: *triggering,
                });
            }
            Effect::MoveSourceCounters { to } => {
                out.push(CoreEffect::MoveSourceCounters { to: r(*to) });
            }
            Effect::CumulativeUpkeep(c) => out.push(CoreEffect::CumulativeUpkeep(c.clone())),
            Effect::CumulativeUpkeepCost(c) => {
                let c = self.cost(c);
                out.push(CoreEffect::CumulativeUpkeepCost(Box::new(c)));
            }
            Effect::CumulativeUpkeepDo(s) => {
                let inner = self.sentences(s)?;
                // Effects that can always be done (CR 118.3 aside): a
                // choice inside ("a creature an opponent controls") isn't
                // supported.
                if !inner
                    .iter()
                    .all(|e| matches!(e, CoreEffect::GainLife { .. } | CoreEffect::AddMana(_)))
                {
                    return self.err("cumulative upkeep's effects gain life or add mana");
                }
                out.push(CoreEffect::CumulativeUpkeepDo(inner));
            }
            Effect::Connive { what } => out.push(CoreEffect::Connive { what: r(*what) }),
            Effect::ConniveN { what, n } => out.push(CoreEffect::ConniveN {
                what: r(*what),
                n: *n,
            }),
            Effect::BecomeSaddledTarget { what } => {
                out.push(CoreEffect::BecomeSaddledTarget { what: r(*what) });
            }
            Effect::BecomePlotted { what } => {
                out.push(CoreEffect::BecomePlotted { what: r(*what) });
            }
            Effect::Door { what, own, lock } => {
                out.push(CoreEffect::Door {
                    what: r(*what),
                    own: *own,
                    lock: *lock,
                });
            }
            Effect::PlotOnResolve { what } => {
                out.push(CoreEffect::PlotOnResolve { what: r(*what) });
            }
            Effect::ExileWithCounter {
                what,
                kind,
                on_resolve,
            } => {
                out.push(CoreEffect::ExileWithCounter {
                    what: r(*what),
                    kind: *kind,
                    on_resolve: *on_resolve,
                });
            }
            Effect::BecomePrepared { what, on } => {
                out.push(CoreEffect::BecomePrepared {
                    what: r(*what),
                    on: *on,
                });
            }
            Effect::LookAtTop { count, of, by, .. } => out.push(CoreEffect::LookAtTop {
                count: *count,
                who: r(of.unwrap_or(Recipient::You)),
                looker: r(by.unwrap_or(Recipient::You)),
            }),
            Effect::RevealTop { who, look, .. } => out.push(CoreEffect::RevealTop {
                who: r(who.unwrap_or(Recipient::You)),
                look: *look,
            }),
            Effect::Piles {
                count,
                reveal,
                face_down,
                separator,
                opponent_chooses,
                form,
                ..
            } => out.push(CoreEffect::Piles {
                count: *count,
                reveal: *reveal,
                face_down: *face_down,
                separator: separator.map(r),
                opponent_chooses: *opponent_chooses,
                form: *form,
            }),
            Effect::DigSplit {
                count,
                of,
                reveal,
                opponent,
                piles,
                rest,
                alternate,
                ..
            } => out.push(CoreEffect::DigSplit {
                count: *count,
                of: r(of.unwrap_or(Recipient::You)),
                reveal: *reveal,
                opponent: *opponent,
                piles: piles.clone(),
                rest: *rest,
                alternate: *alternate,
            }),
            // "then shuffles the rest into their library": the player who
            // revealed.
            Effect::Shuffle {
                who: Recipient::TriggeringPlayer,
                rest: true,
                ..
            } if self.reveal_who.is_some() => out.push(CoreEffect::ShuffleLibrary {
                who: r(self.reveal_who.unwrap_or(Recipient::You)),
            }),
            Effect::Shuffle { who, .. } => out.push(CoreEffect::ShuffleLibrary { who: r(*who) }),
            Effect::MoveCounters {
                from,
                to,
                kind,
                count,
                ..
            } => out.push(CoreEffect::MoveCounters {
                from: r(*from),
                to: r(*to),
                kind: *kind,
                count: *count,
            }),
            Effect::ExileUntilTotal { who, total, .. } => out.push(CoreEffect::ExileUntilTotal {
                who: who.map_or(CoreRecipient::You, r),
                total: *total,
            }),
            Effect::CastAmong {
                words,
                count,
                filter,
                mv,
                below,
                cost,
            } => {
                let filter = filter.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::CastAmong {
                    exiled: words.many(),
                    discarded: *words == crate::ast::AmongWords::DiscardedCard,
                    graveyard: *words == crate::ast::AmongWords::YourGraveyard,
                    count: *count,
                    filter,
                    mv: *mv,
                    below: *below,
                    cost: *cost,
                });
            }
            Effect::ExileUntilCard { who, filter } => out.push(CoreEffect::ExileUntilCard {
                who: who.map_or(CoreRecipient::You, r),
                filter: self.filter(filter),
            }),
            Effect::MayCastThisFromExile => out.push(CoreEffect::MayCastThisFromExile),
            Effect::MayPlayCard {
                until,
                cast,
                free,
                owner,
                rider,
                ..
            } => out.push(CoreEffect::MayPlayCard {
                until: *until,
                cast: *cast,
                free: *free,
                what: None,
                adventure: false,
                rider: core_rider(rider.as_ref()),
                owner: *owner,
                more_opponents: rider.is_some_and(|r| r.more_opponents),
                spells: None,
                one: false,
            }),
            Effect::MayCastExiled {
                free,
                play,
                until,
                owner,
                rider,
                lesser,
                spells,
                one,
                ..
            } => out.push(CoreEffect::MayPlayCard {
                until: *until,
                cast: !*play,
                free: *free,
                what: Some(if *lesser {
                    CoreRecipient::ExiledThisWayYoursAndLesser
                } else {
                    CoreRecipient::ExiledThisWay
                }),
                adventure: false,
                rider: core_rider(rider.as_ref()),
                owner: *owner,
                more_opponents: rider.is_some_and(|r| r.more_opponents),
                spells: spells.as_ref().map(|f| Box::new(self.filter(f))),
                one: *one,
            }),
            Effect::MayPlayTarget {
                what,
                until,
                cast,
                adventure,
                owner,
                rider,
                ..
            } => out.push(CoreEffect::MayPlayCard {
                until: *until,
                cast: *cast,
                free: false,
                what: Some(r(*what)),
                adventure: *adventure,
                rider: core_rider(rider.as_ref()),
                owner: *owner,
                more_opponents: rider.is_some_and(|r| r.more_opponents),
                spells: None,
                one: false,
            }),
            Effect::RevealUntil {
                who, filter, count, ..
            } => {
                self.reveal_who = *who;
                self.reveal_creature = *filter
                    == Filter {
                        types: vec![antikythera_core::card::CardType::Creature],
                        ..Filter::default()
                    };
                out.push(CoreEffect::RevealUntil {
                    who: r(who.unwrap_or(Recipient::You)),
                    filter: self.filter(filter),
                    count: *count,
                });
            }
            Effect::IfCard {
                filter,
                negated,
                shares_type,
                revealed,
                then,
                ..
            } => {
                let then = self.sentences(then)?;
                out.push(CoreEffect::IfCard {
                    filter: self.filter(filter),
                    negated: *negated,
                    shares_type: *shares_type,
                    revealed: *revealed,
                    then,
                });
            }
            Effect::RevealIt { .. } => out.push(CoreEffect::RevealCard),
            // "If you don't, ..." / "If you can't, ...": the optional or
            // chosen action before it set whether it happened (CR 608.2c).
            // "If you don't put a card into your hand this way": no card
            // was (a search that found nothing, a dig that took nothing).
            Effect::IfYouDont {
                then,
                words: crate::ast::DontWords::PutHand | crate::ast::DontWords::DidntPutHand,
                ..
            } => {
                let then = self.sentences(then)?;
                out.push(CoreEffect::IfThisWay {
                    cond: antikythera_core::card::ThisWayCond {
                        verb: antikythera_core::card::ThisWay::PutInHand,
                        filter: None,
                        negated: true,
                        by_you: true,
                        at_least: 0,
                        shared_type: false,
                        shared_color: false,
                    },
                    then,
                });
            }
            Effect::IfYouDont { then, .. } => {
                let mut effects = self.sentences(then)?;
                // "Target opponent may sacrifice ... . If they don't, they
                // lose 2 life" (Braids's Frightful Return): "they" is the
                // player who was asked, not the triggering player.
                if let Some(CoreEffect::PlayerMay { who, .. }) = out.last() {
                    for e in &mut effects {
                        if let CoreEffect::LoseLife { who: w, .. }
                        | CoreEffect::DrawCards { who: w, .. }
                        | CoreEffect::GainLife { who: w, .. } = e
                            && *w == CoreRecipient::TriggeringPlayer
                        {
                            *w = *who;
                        }
                    }
                }
                out.push(CoreEffect::Otherwise(effects));
            }
            Effect::IfYouDontPut { then, .. } => {
                if !matches!(out.last(), Some(CoreEffect::IfCard { .. })) {
                    return self.err("`if you dont put it` needs `if it is ...` before it");
                }
                let effects = self.sentences(then)?;
                out.push(CoreEffect::Otherwise(effects));
            }
            Effect::DrawReveal => out.push(CoreEffect::DrawReveal),
            Effect::DrawAnother => out.push(CoreEffect::DrawCards {
                count: Num::N(1),
                who: CoreRecipient::You,
            }),
            Effect::DiscardIt => out.push(CoreEffect::PutCard {
                what: antikythera_core::card::CardSet::It,
                to: antikythera_core::card::CardDest::Graveyard,
                random: false,
            }),
            Effect::PutCard {
                what,
                to,
                random,
                rest,
                attacking,
                who,
                ..
            } => {
                use crate::ast::CardWords;
                use antikythera_core::card::CardSet;
                // "That player puts that card onto the battlefield"
                // (Transmogrify): the card enters under that player's
                // control (CR 110.2a), so that player does the putting.
                if let Some(w) = who
                    && *w != Recipient::You
                    && matches!(to, antikythera_core::card::CardDest::Battlefield { .. })
                {
                    if *attacking || rest.is_some() {
                        return self
                            .err("another player's put onto the battlefield takes no rider");
                    }
                    let mut inner = Vec::new();
                    self.effect(
                        &Effect::PutCard {
                            what: *what,
                            to: *to,
                            who: None,
                            that_player: false,
                            their: false,
                            random: false,
                            rest: None,
                            attacking: false,
                        },
                        &mut inner,
                    )?;
                    // "That player" is the player who revealed.
                    let w = match (*w, self.reveal_who) {
                        (Recipient::TriggeringPlayer, Some(rw)) => rw,
                        (w, _) => w,
                    };
                    out.push(CoreEffect::PlayerDoes {
                        who: r(w),
                        effects: inner,
                    });
                    return Ok(());
                }
                out.push(CoreEffect::PutCard {
                    what: match what {
                        CardWords::It
                        | CardWords::ThatCard
                        | CardWords::TheNonland
                        | CardWords::TheCreature
                        | CardWords::TheRevealedCard => CardSet::It,
                        CardWords::AllRevealed
                        | CardWords::RevealedNotCast
                        | CardWords::Those
                        | CardWords::TheRevealed
                        | CardWords::TheRest => CardSet::Revealed,
                        CardWords::OtherRevealed => CardSet::OtherRevealed,
                        // The reveal stopped at the creature card, if any.
                        CardWords::NoncreatureRevealed if self.reveal_creature => {
                            CardSet::OtherRevealed
                        }
                        CardWords::NoncreatureRevealed => {
                            return self.err(
                                "`all noncreature revealed` needs a `reveals until creature card` before it",
                            );
                        }
                        CardWords::ExiledUnlessCast
                        | CardWords::ExiledIfNotCast
                        | CardWords::ExiledOtherwise
                        | CardWords::ExiledIfNotCastThisWay => CardSet::ItUnlessCast,
                        CardWords::RestOfExiled | CardWords::NotCastThisWay => {
                            CardSet::RestOfExiled
                        }
                    },
                    to: *to,
                    random: *random,
                });
                // "... and the rest on the bottom of your library in a
                // random order": the other revealed cards.
                if let Some((to, random)) = rest {
                    out.push(CoreEffect::PutCard {
                        what: CardSet::OtherRevealed,
                        to: *to,
                        random: *random,
                    });
                }
                // "Put that card onto the battlefield tapped and attacking"
                // (CR 508.4): the card the first part put.
                if *attacking {
                    if !matches!(what, CardWords::It | CardWords::ThatCard) {
                        return self.err("`tapped and attacking` takes `it` or `that card`");
                    }
                    out.push(CoreEffect::EnteredAttack);
                }
            }
            Effect::ExileTop {
                count, who, face, ..
            } => out.push(CoreEffect::ExileTop {
                who: who.map_or(CoreRecipient::You, r),
                count: *count,
                face: *face,
            }),
            Effect::ExilePlayable {
                count,
                until,
                choose,
                from,
                face_down,
                cond,
                rider,
                alt,
                by,
                spells,
                dig,
                dig_graveyard,
                ..
            } => {
                let cond = cond.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                let base = CoreEffect::ExilePlayable {
                    count: *count,
                    until: *until,
                    choose: *choose,
                    from: from.map(r),
                    face_down: *face_down,
                    cond,
                    rider: core_rider(rider.as_ref()),
                    by: by.map(r),
                    cast_only: *spells,
                    dig: *dig,
                    dig_graveyard: *dig_graveyard,
                };
                // CR 608.2c: "If this spell's additional cost was paid,
                // exile the top three cards instead.": the same impulse,
                // with the other count.
                if let Some(a) = alt {
                    let mut changed = base.clone();
                    if let CoreEffect::ExilePlayable { count, .. } = &mut changed {
                        *count = a.1;
                    }
                    let cond = self.instead_cond(&a.0);
                    out.push(CoreEffect::Instead {
                        cond,
                        base: vec![base],
                        alt: vec![changed],
                    });
                } else {
                    out.push(base);
                }
            }
            Effect::Dig {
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
                alt,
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
                transform,
                per,
                ..
            } => {
                let field = field.as_ref().map(|fd| antikythera_core::card::DigField {
                    cond: fd.cond.as_ref().map(|c| {
                        let c = self.static_cond(c);
                        self.pool.intern_condition(c)
                    }),
                    max_mv: fd.max_mv.map(|m| u8::try_from(m).unwrap_or(u8::MAX)),
                    haste: fd.haste,
                });
                let base = CoreEffect::Dig {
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
                    field,
                    second: second.as_ref().map(|s| Box::new((self.filter(&s.0), s.1))),
                    count: *count,
                    filter: filter.as_ref().map(|f| self.filter(f)),
                    optional: *optional,
                    all: *all,
                    rest_graveyard: *rest_graveyard,
                    take: *take,
                    take_num: *take_num,
                    total_mv: *total_mv,
                    also: also.as_ref().map(|f| self.filter(f)),
                    also2: also2.as_ref().map(|f| self.filter(f)),
                    random: *random,
                    top: *top,
                    onto: *onto,
                    shuffle: *shuffle,
                    at_random: *at_random,
                    split: split.as_ref().map(|(f, _)| self.filter(f)),
                    until: *until,
                };
                // CR 608.2c: "If this spell was kicked, put two of those
                // cards into your hand instead.": the same dig, changed.
                if let Some(a) = alt {
                    let mut changed = base.clone();
                    if let CoreEffect::Dig {
                        count,
                        take,
                        all,
                        onto,
                        ..
                    } = &mut changed
                    {
                        if let Some(c) = a.count {
                            *count = c;
                        }
                        if let Some(k) = a.take {
                            *take = k;
                        }
                        *all |= a.all;
                        if a.onto.is_some() {
                            *onto = a.onto;
                        }
                    }
                    let cond = self.instead_cond(&a.cond);
                    out.push(CoreEffect::Instead {
                        cond,
                        base: vec![base],
                        alt: vec![changed],
                    });
                } else if matches!(count, antikythera_core::card::Num::Count(_))
                    && matches!(&base, CoreEffect::Dig { filter: Some(f), .. }
                        if f.status.bound.is_some_and(|b| b.n == antikythera_core::card::Num::X))
                {
                    // "look at the top X cards of your library, where X is
                    // this creature's power. You may exile an instant or
                    // sorcery card with mana value X or less from among
                    // them." (Keldon Flamesage): the take's X is the count.
                    out.push(CoreEffect::WithX {
                        n: *count,
                        then: vec![base],
                    });
                } else {
                    out.push(base);
                }
                // "If it's a double-faced card, you may transform it.": the
                // card put (only a double-faced one is offered).
                if *transform {
                    out.push(CoreEffect::YouMay(vec![CoreEffect::Transform {
                        what: CoreRecipient::CreatedObject,
                    }]));
                }
            }
            Effect::Modes(modes) => {
                let modes = self.nested(|c| c.modes(modes, false, false))?;
                out.push(CoreEffect::Modes(modes));
            }
            // "Choose two —": the pairs of modes are the modes.
            Effect::ModesTwo(modes) => {
                let modes = self.nested(|c| c.modes(modes, false, true))?;
                out.push(CoreEffect::Modes(modes));
            }
            Effect::ModesOf(head, modes) => {
                let modes = self.nested(|c| c.head_modes(*head, modes))?;
                out.push(CoreEffect::Modes(modes));
            }
            // "choose one. If ..., choose one or more instead." (CR 700.2):
            // `choose one or more`'s sets, those of more than one mode only
            // while the condition holds.
            Effect::ModesIf(cond, modes) => {
                let mut modes =
                    self.nested(|c| c.head_modes(crate::ast::ModeHead::OneOrMore, modes))?;
                let c = self.static_cond(cond);
                let c = self.pool.intern_condition(c);
                for m in &mut modes {
                    if m.split.is_some() {
                        m.when = Some(c);
                    }
                }
                out.push(CoreEffect::Modes(modes));
            }
            Effect::SwitchPt { to } => out.push(CoreEffect::SwitchPt { to: r(*to) }),
            Effect::GrantFlashback {
                to,
                harmonize,
                free,
                embalm,
                ..
            } => {
                out.push(CoreEffect::GrantFlashback {
                    to: r(*to),
                    harmonize: *harmonize,
                    free: *free,
                    embalm: *embalm,
                });
            }
            Effect::LoyaltyAnyTime(f) => {
                let f = self.filter(f);
                out.push(CoreEffect::LoyaltyAnyTime(Box::new(f)));
            }
            Effect::LoyaltyTwice(f) => {
                let f = self.filter(f);
                out.push(CoreEffect::LoyaltyTwice(Box::new(f)));
            }
            Effect::LoyaltyAgain => out.push(CoreEffect::LoyaltyAgain),
            Effect::TopPermission(t) => {
                if t.more.cond.is_some() || t.more.flash {
                    return self.err("a permission until end of turn takes no condition or flash");
                }
                let spells = t.spells.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::TopPermission(Box::new(
                    antikythera_core::card::TopPlay {
                        lands: t.lands,
                        spells,
                        look: t.more.look,
                        life: t.more.life,
                        face_down: false,
                    },
                )));
            }
            // "... face down. You may look at it for as long as it remains
            // exiled." (CR 406.3): the exile before it lets its controller
            // look.
            Effect::MayLookRemains(_) => match out.last_mut() {
                Some(
                    CoreEffect::ExileTop { face, .. } | CoreEffect::ExileFromHand { face, .. },
                ) if *face == antikythera_core::card::ExileFace::Down => {
                    *face = antikythera_core::card::ExileFace::Look;
                }
                _ => {
                    return self.err(
                        "`may look remains` needs a face-down `exile top` or `exile ... from hand` before it",
                    );
                }
            },
            Effect::LookFaceDownThisTurn => {
                out.push(CoreEffect::TopPermission(Box::new(
                    antikythera_core::card::TopPlay {
                        lands: false,
                        spells: None,
                        look: false,
                        life: false,
                        face_down: true,
                    },
                )));
            }
            Effect::GraveCastTurn {
                cards,
                rider,
                subtype,
            } => {
                let cards = self.filter(cards);
                let mut rider = rider.clone();
                rider.subtype = subtype.as_ref().map(|s| self.pool.subtype(s));
                out.push(CoreEffect::GraveCastTurn {
                    cards,
                    rider: Box::new(rider),
                });
            }
            Effect::GrantFlashbackAll(f) => {
                let f = self.filter(f);
                out.push(CoreEffect::GrantFlashbackAll(f));
            }
            Effect::GrantGraveyardCast(f) => {
                let f = self.filter(f);
                out.push(CoreEffect::GrantGraveyardCast(f));
            }
            // One or the other, chosen as it resolves (CR 608.2d).
            Effect::ProtectionOr { to, filter } => {
                let mut list = Vec::new();
                self.effect(
                    &Effect::GrantAbility {
                        ability: Box::new(Ability::Protection(filter.clone())),
                        to: *to,
                    },
                    &mut list,
                )?;
                list.push(CoreEffect::OfChoice {
                    to: r(*to),
                    kind: antikythera_core::card::ChoiceKind::Color { except: None },
                    protection: true,
                    in_addition: false,
                });
                out.push(CoreEffect::OneOf(list));
            }
            // CR 205.1b: added to its other types, until end of turn.
            Effect::AllLandTypes { to } => {
                let basics: Vec<String> = ["Plains", "Island", "Swamp", "Mountain", "Forest"]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
                out.push(CoreEffect::Animate {
                    to: r(*to),
                    types: TypeSet::EMPTY,
                    subtypes: self.subtypes(&basics),
                    pt: None,
                    colors: None,
                    keywords: KeywordSet::NONE,
                    indefinite: false,
                    loses_abilities: false,
                    in_addition: true,
                    supertype: None,
                    name: None,
                    size: None,
                });
            }
            // Layer 4, then layer 6: the abilities removed, then the one
            // it has granted (a later timestamp, CR 613.7).
            Effect::LosesLandTypes { to, abilities, has } => {
                out.push(CoreEffect::LoseLandTypes { to: r(*to) });
                if *abilities {
                    out.push(CoreEffect::Animate {
                        to: r(*to),
                        types: TypeSet::of([]),
                        subtypes: self.subtypes(&[]),
                        pt: None,
                        colors: None,
                        keywords: KeywordSet::NONE,
                        indefinite: false,
                        loses_abilities: true,
                        in_addition: false,
                        supertype: None,
                        name: None,
                        size: None,
                    });
                }
                if let Some(a) = has {
                    let def = self.granted_ability(a)?;
                    let id = self.pool.register_ability(def);
                    out.push(CoreEffect::GrantAbility {
                        ability: id,
                        to: r(*to),
                    });
                }
            }
            Effect::CreatureTypes { to, all } => out.push(CoreEffect::CreatureTypes {
                to: r(*to),
                all: *all,
            }),
            Effect::SkipNext { who, what, .. } => out.push(CoreEffect::SkipNext {
                who: r(*who),
                what: *what,
            }),
            // "When this creature enters, tap it and up to one target
            // creature an opponent controls. They don't untap during their
            // controllers' next untap steps." (Dragon Turtle): "they" is
            // what the sentence before tapped.
            Effect::SkipNextUntap {
                to: Recipient::TriggeringThey,
                ..
            } if out
                .iter()
                .rev()
                .take_while(|e| matches!(e, CoreEffect::Tap { .. }))
                .count()
                >= 2 =>
            {
                let tapped: Vec<_> = out
                    .iter()
                    .rev()
                    .take_while(|e| matches!(e, CoreEffect::Tap { .. }))
                    .filter_map(|e| match e {
                        CoreEffect::Tap { to } => Some(*to),
                        _ => None,
                    })
                    .collect();
                for to in tapped.into_iter().rev() {
                    out.push(CoreEffect::SkipNextUntap { to });
                }
            }
            Effect::SkipNextUntap { to, .. } => out.push(CoreEffect::SkipNextUntap { to: r(*to) }),
            Effect::ExtraTurns { who, n, no_powerup } => out.push(CoreEffect::ExtraTurns {
                who: r(*who),
                n: *n,
                no_powerup: *no_powerup,
            }),
            Effect::AdditionalPhases { combats, main, .. } => {
                out.push(CoreEffect::AdditionalPhases {
                    combats: *combats,
                    main: *main,
                });
            }
            Effect::AddedCombatAttackers(f) => {
                out.push(CoreEffect::AddedCombatAttackers(self.filter(f)));
            }
            Effect::ExtraSteps {
                step,
                n,
                after_phase,
                ..
            } => out.push(CoreEffect::ExtraSteps {
                step: *step,
                n: *n,
                after_phase: *after_phase,
            }),
            Effect::CantBeRegenerated { to } => {
                out.push(CoreEffect::CantBeRegenerated { to: r(*to) });
            }
            Effect::AssignsNoCombatDamage { to } => {
                out.push(CoreEffect::AssignsNoCombatDamage { to: r(*to) });
            }
            Effect::BlocksIfAble { blocker, attacker } => out.push(CoreEffect::BlocksIfAble {
                blocker: r(*blocker),
                attacker: r(*attacker),
            }),
            Effect::CantBlockThis { blocker, attacker } => out.push(CoreEffect::CantBlockThis {
                blocker: r(*blocker),
                attacker: r(*attacker),
            }),
            Effect::ReturnChosen { count, filter, who } => out.push(CoreEffect::ReturnChosen {
                who: who.map_or(CoreRecipient::You, r),
                filter: self.filter(filter).who(Who::You),
                count: *count,
            }),
            Effect::GrantAbility { ability, to } => {
                let def = self.granted_ability(ability)?;
                // A player has only protection ("You gain protection from
                // everything") and "spells you cast have flash" of the
                // abilities granted to it (`Effect::GrantAbility` in the
                // engine); any other would gate and do nothing.
                if matches!(to, Recipient::You | Recipient::EachOpponent)
                    && !matches!(def, AbilityDef::Protection(_))
                    && !matches!(&def, AbilityDef::CostChange(cc)
                    if cc.grant.as_ref().is_some_and(|g| g.keywords
                        == antikythera_core::card::KeywordSet::of([
                            antikythera_core::card::Keyword::Flash,
                        ])))
                {
                    return self.err(
                        "a player gains only protection or \"spells you cast have flash\"; other abilities granted to a player do nothing",
                    );
                }
                let id = self.pool.register_ability(def);
                out.push(CoreEffect::GrantAbility {
                    ability: id,
                    to: r(*to),
                });
            }
            // The loss first, then each grant: later timestamps in layer 6
            // (CR 613.7), so the granted abilities stay.
            Effect::GainsAndLoses {
                to,
                abilities,
                indefinite,
                keeps,
            } => {
                let mut effects = vec![CoreEffect::Animate {
                    to: r(*to),
                    types: TypeSet::of([]),
                    subtypes: self.subtypes(&[]),
                    pt: None,
                    colors: None,
                    keywords: KeywordSet::NONE,
                    indefinite: *indefinite,
                    loses_abilities: true,
                    in_addition: false,
                    supertype: None,
                    name: None,
                    size: None,
                }];
                if *keeps {
                    effects.clear();
                }
                let mut grants = Vec::new();
                for a in abilities {
                    let def = self.granted_ability(a)?;
                    let id = self.pool.register_ability(def);
                    grants.push(CoreEffect::GrantAbility {
                        ability: id,
                        to: r(*to),
                    });
                }
                if *indefinite {
                    effects.push(CoreEffect::Lasting {
                        lasting: antikythera_core::card::Lasting::Forever,
                        effects: grants,
                    });
                } else {
                    effects.extend(grants);
                }
                out.extend(effects);
            }
            // "a creature card and/or a land card": a choice of each in
            // turn, either declined.
            Effect::PutFromHand {
                filter,
                tapped,
                also,
                attacking,
                blocking,
            } => {
                for f in std::iter::once(filter).chain(also) {
                    out.push(CoreEffect::PutFromHand {
                        filter: self.filter(f),
                        tapped: *tapped,
                    });
                    if *attacking {
                        out.push(CoreEffect::EnteredAttack);
                    }
                    // "blocking that creature" (Aetherplasm).
                    if *blocking {
                        out.push(CoreEffect::EnteredBlock {
                            what: CoreRecipient::TriggeringObject,
                        });
                    }
                }
            }
            // "it enters tapped and attacking" (CR 508.4): the card just
            // put onto the battlefield, tapped, attacking what the source
            // attacks (as `put ... onto battlefield tapped and attacking`).
            Effect::EntersTappedAttacking => {
                out.push(CoreEffect::Tap {
                    to: CoreRecipient::CreatedObject,
                });
                out.push(CoreEffect::EnteredAttack);
            }
            Effect::IfThisWay(c, inner) => {
                let then = self.sentences(inner)?;
                let cond = self.this_way_cond(c);
                out.push(CoreEffect::IfThisWay { cond, then });
            }
            Effect::IfExcessDamage(inner, _) => {
                let then = self.sentences(inner)?;
                out.push(CoreEffect::IfExcessDamage(then));
            }
            Effect::PutMilledThatCardToHand => out.push(CoreEffect::ChooseAct {
                act: antikythera_core::card::ChooseAct::MilledToHand,
                filter: antikythera_core::card::ObjFilter::default(),
                count: antikythera_core::card::Num::N(1),
                up_to: false,
            }),
            Effect::ExileDiscardedIt => out.push(CoreEffect::ChooseAct {
                act: antikythera_core::card::ChooseAct::DiscardedToExile,
                filter: antikythera_core::card::ObjFilter::default(),
                count: antikythera_core::card::Num::N(1),
                up_to: false,
            }),
            Effect::PutDiscardedIt => out.push(CoreEffect::ChooseAct {
                act: antikythera_core::card::ChooseAct::DiscardedToBattlefield,
                filter: antikythera_core::card::ObjFilter::default(),
                count: antikythera_core::card::Num::N(1),
                up_to: false,
            }),
            Effect::Either { conds, then, .. } => {
                let mut checks = Vec::new();
                for c in conds {
                    let mut one = Vec::new();
                    self.effect(c, &mut one)?;
                    let check = match one.as_slice() {
                        [
                            CoreEffect::IfTarget {
                                n,
                                filter,
                                negated: false,
                                ..
                            },
                        ] => antikythera_core::card::EffectCond::Target {
                            n: *n,
                            filter: filter.clone(),
                        },
                        [CoreEffect::IfCondition(i, _)] => {
                            antikythera_core::card::EffectCond::Static(*i)
                        }
                        [CoreEffect::IfThisWay { cond, .. }] => {
                            antikythera_core::card::EffectCond::ThisWay(cond.clone())
                        }
                        [CoreEffect::IfYouDo(_)] => antikythera_core::card::EffectCond::Did,
                        _ => {
                            return self.err(
                                "`either` joins target, condition, `this way`, and `you do` checks",
                            );
                        }
                    };
                    checks.push(check);
                }
                let then = self.sentences(then)?;
                out.push(CoreEffect::IfAny {
                    conds: checks,
                    then,
                });
            }
            Effect::ChooseAct {
                act,
                count,
                up_to,
                filter,
                ..
            } => out.push(CoreEffect::ChooseAct {
                // The host's group, by its pool filter (Gilgamesh).
                act: match *act {
                    antikythera_core::card::ChooseAct::AttachThisWayTo(g) => {
                        antikythera_core::card::ChooseAct::AttachThisWayTo(
                            self.groups[usize::from(g)],
                        )
                    }
                    a => a,
                },
                filter: self.filter(filter),
                count: if *count == Num::N(crate::ast::ONE_OR_MORE) {
                    Num::N(crate::ast::ANY_NUMBER)
                } else {
                    *count
                },
                up_to: *up_to,
            }),
            Effect::OneOf(options) => {
                let mut list = Vec::new();
                for o in options {
                    let mut one = Vec::new();
                    self.effect(o, &mut one)?;
                    if one.len() != 1 {
                        return self.err("each alternative of `or` must be one effect");
                    }
                    list.extend(one);
                }
                out.push(CoreEffect::OneOf(list));
            }
            Effect::GrantChoice { to, keywords } => out.push(CoreEffect::OneOf(
                keywords
                    .iter()
                    .map(|k| CoreEffect::Grant {
                        keywords: KeywordSet::of([*k]),
                        to: r(*to),
                    })
                    .collect(),
            )),
            Effect::DiscardUnless { who, count, filter } => {
                out.push(CoreEffect::DiscardUnless {
                    who: who.map_or(CoreRecipient::You, r),
                    count: *count,
                    filter: self.filter(filter),
                });
            }
            Effect::DiscardAll {
                who, filter, one, ..
            } => {
                let filter = filter.as_ref().map(|f| self.filter(f));
                out.push(CoreEffect::DiscardAll {
                    who: who.map_or(CoreRecipient::You, r),
                    filter,
                    one: *one,
                });
            }
            Effect::AddPoison { count, who } => out.push(CoreEffect::AddPoison {
                count: *count,
                who: r(*who),
            }),
            Effect::AddEnergy { count, who } => out.push(CoreEffect::AddEnergy {
                count: *count,
                who: r(*who),
            }),
            Effect::PayEnergy(n) => out.push(CoreEffect::PayEnergy(*n)),
        }
        Ok(())
    }

    fn trigger_obj(&mut self, t: &TriggerObj) -> CoreTriggerObj {
        match t {
            TriggerObj::This => CoreTriggerObj::This,
            // "this creature or equipped creature" (reconfigure): the
            // source, or what it's attached to.
            // "Syr Carah or an instant or sorcery spell you control": the
            // filter can't match the source itself, so it's added.
            TriggerObj::ThisOr(f)
                if f.or.is_none()
                    && (f.enchanted
                        || (f.types.len() + f.any_types.len() > 0
                            && f.types.iter().chain(&f.any_types).all(|t| {
                                matches!(
                                    t,
                                    antikythera_core::card::CardType::Instant
                                        | antikythera_core::card::CardType::Sorcery
                                )
                            }))) =>
            {
                let mut g = self.filter(f);
                g.or = Some(Box::new(ObjFilter::this()));
                CoreTriggerObj::Filter(g)
            }
            TriggerObj::Filter(f) | TriggerObj::ThisOr(f) => CoreTriggerObj::Filter(self.filter(f)),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per trigger
    fn trigger(&mut self, t: &Trigger) -> TriggerSpec {
        match t {
            Trigger::When(inner) => self.trigger(inner),
            Trigger::State(c) => {
                let c = self.static_cond(c);
                TriggerSpec::State(self.pool.intern_condition(c))
            }
            Trigger::Enters(o) => TriggerSpec::Enters(self.trigger_obj(o)),
            Trigger::Dies(o) | Trigger::PutInGraveyard { obj: o, .. } => {
                TriggerSpec::Dies(self.trigger_obj(o))
            }
            Trigger::DiesOrExiled(o, _) => TriggerSpec::DiesOrExiled(self.trigger_obj(o)),
            Trigger::EveryStep(step) => TriggerSpec::BeginningOfStep {
                step: *step,
                whose: Who::Any,
            },
            // CR 505.1a: each main phase after a combat is a postcombat
            // main phase; the step event begins each.
            Trigger::EachOfYourPostcombatMain => TriggerSpec::BeginningOfStep {
                step: antikythera_core::turn::Step::PostcombatMain,
                whose: Who::You,
            },
            // CR 505.1: each main phase, precombat or postcombat. The pair
            // is in the order opposite to `NextMainPhase`'s (the delayed
            // "your next main phase"), so the two decompile apart.
            Trigger::EachOfYourMain => TriggerSpec::Either(Box::new((
                TriggerSpec::BeginningOfStep {
                    step: antikythera_core::turn::Step::PostcombatMain,
                    whose: Who::You,
                },
                TriggerSpec::BeginningOfStep {
                    step: antikythera_core::turn::Step::PrecombatMain,
                    whose: Who::You,
                },
            ))),
            Trigger::EachPlayersEndStep => TriggerSpec::BeginningOfStep {
                step: antikythera_core::turn::Step::End,
                whose: Who::Any,
            },
            Trigger::EachPlayersCombat => TriggerSpec::BeginningOfStep {
                step: antikythera_core::turn::Step::BeginningOfCombat,
                whose: Who::Any,
            },
            Trigger::NextMainPhase => TriggerSpec::Either(Box::new((
                TriggerSpec::BeginningOfStep {
                    step: antikythera_core::turn::Step::PrecombatMain,
                    whose: Who::You,
                },
                TriggerSpec::BeginningOfStep {
                    step: antikythera_core::turn::Step::PostcombatMain,
                    whose: Who::You,
                },
            ))),
            Trigger::NextUpkeep => TriggerSpec::BeginningOfStep {
                step: antikythera_core::turn::Step::Upkeep,
                whose: Who::Any,
            },
            Trigger::BeginningOfStep { step, whose } => TriggerSpec::BeginningOfStep {
                step: *step,
                whose: *whose,
            },
            Trigger::AttachedStep(step) => TriggerSpec::AttachedControllersStep(*step),
            Trigger::ChosenStep(step) => TriggerSpec::ChosenPlayersStep(*step),
            Trigger::TheirNextStep(step) | Trigger::ThatPlayersNextStep(step) => {
                TriggerSpec::TheirNextStep(*step)
            }
            Trigger::ThatTurnsStep(step) => TriggerSpec::ThatExtraTurnStep(*step),
            Trigger::Attacks(o) => TriggerSpec::Attacks(self.trigger_obj(o)),
            Trigger::AttacksFirstTime(o) => TriggerSpec::AttacksFirstTime(self.trigger_obj(o)),
            Trigger::AttacksBattle(o) => TriggerSpec::AttacksBattle(self.trigger_obj(o)),
            Trigger::AttacksOpponent(o) => TriggerSpec::AttacksOpponent(self.trigger_obj(o)),
            Trigger::UnlocksDoor => TriggerSpec::UnlocksDoor { door: 0 },
            Trigger::BecomesLevel(n) => TriggerSpec::BecomesStage(n - 1),
            Trigger::Chapter(ns) => TriggerSpec::Chapter(ns.iter().fold(0u16, |m, n| m | 1 << n)),
            Trigger::FullyUnlocks => TriggerSpec::FullyUnlocks { whose: Who::You },
            Trigger::DealsCombatDamageToPlayerOrBattle(o) => {
                TriggerSpec::DealsCombatDamageToPlayerOrBattle(self.trigger_obj(o))
            }
            Trigger::DealsCombatDamageToPlayerOrPlaneswalker(o) => {
                TriggerSpec::DealsCombatDamageToPlayerOrPlaneswalker(self.trigger_obj(o))
            }
            Trigger::AttacksAlone(o) => TriggerSpec::AttacksAlone(self.trigger_obj(o)),
            Trigger::AttacksPlayerAlone(o) => TriggerSpec::AttacksPlayerAlone(self.trigger_obj(o)),
            Trigger::OneOrMoreAttack(f, player, min) => TriggerSpec::AttacksWithFilter {
                filter: self.filter(f),
                player: *player,
                min: if *min > 1 { *min } else { 0 },
                planeswalkers: false,
            },
            Trigger::CreaturesYouControlAttack => TriggerSpec::AttacksWith {
                this: false,
                min: 1,
            },
            Trigger::ThisToGraveyard => TriggerSpec::ThisToGraveyard,
            Trigger::OpponentCreaturesAttack(min) => TriggerSpec::PlayerAttacksWith {
                whose: Who::Opponents,
                min: *min,
            },
            Trigger::CreaturesAttack(min) => TriggerSpec::PlayerAttacksWith {
                whose: Who::Any,
                min: *min,
            },
            Trigger::PlayerAttacksWith { whose, min } => TriggerSpec::PlayerAttacksWith {
                whose: *whose,
                min: *min,
            },
            Trigger::AttacksWith { this, min } => TriggerSpec::AttacksWith {
                this: *this,
                min: *min,
            },
            Trigger::AttacksWithPower { power, .. } => TriggerSpec::AttacksWithPower(*power),
            Trigger::AttacksUnblocked(o) => TriggerSpec::AttacksUnblocked(self.trigger_obj(o)),
            Trigger::BecomesBlocked(o) => TriggerSpec::BecomesBlocked(self.trigger_obj(o)),
            Trigger::BlocksOrBlocked(o) => TriggerSpec::BlocksOrBlocked(self.trigger_obj(o)),
            Trigger::AttacksOrBlocks(o) => TriggerSpec::AttacksOrBlocks(self.trigger_obj(o)),
            Trigger::Leaves(o) => TriggerSpec::Leaves(self.trigger_obj(o)),
            Trigger::LeavesWithoutDying(o) => TriggerSpec::LeavesWithoutDying(self.trigger_obj(o)),
            Trigger::ExiledWhileCrafting => TriggerSpec::ExiledWhileCrafting,
            Trigger::ReturnedToHand(o) => TriggerSpec::ReturnedToHand(self.trigger_obj(o)),
            Trigger::Blocks(o) => TriggerSpec::Blocks(self.trigger_obj(o)),
            Trigger::BlocksMany(o, n) => TriggerSpec::BlocksMany(self.trigger_obj(o), *n),
            Trigger::CreaturesBlock => TriggerSpec::CreaturesBlock,
            Trigger::BlockPair {
                obj,
                other,
                blocks,
                blocked,
                any,
                ..
            } => TriggerSpec::BlockPair {
                what: self.trigger_obj(obj),
                other: self.filter(other),
                blocks: *blocks,
                blocked: *blocked,
                any: *any,
            },
            Trigger::DealsCombatDamageToPlayer(o) | Trigger::DealsCombatDamageToDefending(o) => {
                TriggerSpec::DealsCombatDamageToPlayer(self.trigger_obj(o))
            }
            Trigger::GainsLife { whose } => TriggerSpec::GainsLife { whose: *whose },
            Trigger::LosesLife { whose } => TriggerSpec::LosesLife { whose: *whose },
            Trigger::LosesLifeFirst { whose } => TriggerSpec::LosesLifeFirst { whose: *whose },
            Trigger::SurveilsFirst { whose } => TriggerSpec::SurveilsFirst { whose: *whose },
            Trigger::GainsLifeFirst { whose } => TriggerSpec::GainsLifeFirst { whose: *whose },
            Trigger::RollsDice { whose } => TriggerSpec::RollsDice { whose: *whose },
            Trigger::RollsNatural { result } => TriggerSpec::RollsNatural {
                whose: Who::You,
                result: *result,
            },
            Trigger::DayNight => TriggerSpec::DayNight,
            Trigger::Sacrificed { obj, whose } => TriggerSpec::Sacrificed {
                what: self.trigger_obj(obj),
                whose: *whose,
            },
            Trigger::WinsFlip { whose } => TriggerSpec::WinsFlip { whose: *whose },
            Trigger::CastsSpell {
                whose,
                noncreature,
                instant_or_sorcery,
                or_copy,
            } => TriggerSpec::CastsSpell {
                whose: *whose,
                noncreature: *noncreature,
                instant_or_sorcery: *instant_or_sorcery,
                or_copy: *or_copy,
            },
            Trigger::BecomesTarget(o) | Trigger::BecomesTargetWhenever(o) => {
                TriggerSpec::BecomesTarget(self.trigger_obj(o))
            }
            Trigger::TargetedByOpponent => TriggerSpec::TargetedByOpponent,
            Trigger::TargetedByYourAbility => TriggerSpec::TargetedByYourAbility,
            Trigger::TargetedBy {
                obj,
                spells,
                whose,
                or_spell,
                spell,
                ..
            } => TriggerSpec::TargetedBy {
                what: self.trigger_obj(obj),
                spells: *spells,
                whose: *whose,
                or_spell: *or_spell,
                spell: spell.as_ref().map(|f| Box::new(self.filter(f))),
            },
            Trigger::TargetedFirstTime => TriggerSpec::TargetedFirstTime,
            Trigger::TargetedByYouFirstTime => TriggerSpec::TargetedByYouFirstTime,
            Trigger::TurnedFaceUp(o) => TriggerSpec::TurnedFaceUp(self.trigger_obj(o)),
            Trigger::Exploits => TriggerSpec::Exploits,
            // Compiled by the card (`haunted`), as a dies trigger.
            Trigger::HauntedDies => TriggerSpec::Dies(CoreTriggerObj::This),
            Trigger::BecomesPlotted => TriggerSpec::BecomesPlotted,
            Trigger::Foretells => TriggerSpec::Foretells,
            Trigger::DrawsNth {
                whose, n, or_next, ..
            } => TriggerSpec::DrawsNth {
                whose: *whose,
                n: *n,
                or_next: *or_next,
            },
            Trigger::BecomesTapped(o) => TriggerSpec::BecomesTapped(self.trigger_obj(o)),
            Trigger::TappedForTeamwork(o) => TriggerSpec::TappedForTeamwork(self.trigger_obj(o)),
            Trigger::BecomesAttachedTo(f) => TriggerSpec::BecomesAttachedTo(self.filter(f)),
            Trigger::AuraAttachedTo {
                aura,
                to,
                mv_at_most_aura,
            } => TriggerSpec::AuraAttachedTo {
                aura: self.filter(aura),
                to: self.filter(to),
                mv_at_most_aura: *mv_at_most_aura,
            },
            // Compiled as `AbilityDef::ManaTrigger` by `ability`.
            Trigger::TappedForMana(..) => unreachable!("a triggered mana ability"),
            Trigger::TapsForMana { what, whose } => TriggerSpec::TapsForMana {
                what: self.trigger_obj(what),
                whose: *whose,
            },
            Trigger::BecomesUntapped(o) => TriggerSpec::BecomesUntapped(self.trigger_obj(o)),
            Trigger::CountersPut { obj, kind } => TriggerSpec::CountersPut {
                what: self.trigger_obj(obj),
                kind: *kind,
            },
            Trigger::NthCounterPut { kind, n } => TriggerSpec::NthCounterPut { kind: *kind, n: *n },
            Trigger::LastCounterRemoved { kind } => TriggerSpec::LastCounterRemoved { kind: *kind },
            Trigger::CountersRemoved {
                obj,
                kind,
                one_or_more,
            } => TriggerSpec::CountersRemoved {
                what: self.trigger_obj(obj),
                kind: *kind,
                one_or_more: *one_or_more,
            },
            // "on one or more other Heroes you control": once for the
            // permanents one instruction put counters on (CR 603.2c).
            Trigger::YouPutCounters {
                obj,
                kind,
                many: true,
            } => TriggerSpec::Batch(Box::new(TriggerSpec::YouPutCounters {
                what: self.trigger_obj(obj),
                kind: *kind,
            })),
            Trigger::YouPutCounters { obj, kind, .. } => TriggerSpec::YouPutCounters {
                what: self.trigger_obj(obj),
                kind: *kind,
            },
            Trigger::DealtDamage(o) => TriggerSpec::DealtDamage(self.trigger_obj(o)),
            Trigger::DealtDamageAtLeast(o, n) => {
                TriggerSpec::DealtDamageAtLeast(self.trigger_obj(o), *n)
            }
            Trigger::OpponentDealtAtLeast { this, n } => {
                TriggerSpec::OpponentDealtAtLeast { this: *this, n: *n }
            }
            Trigger::DealsDamageAtLeast(o, n) => {
                TriggerSpec::DealsDamageAtLeast(self.trigger_obj(o), *n)
            }
            Trigger::DiesUnderYourControl => TriggerSpec::DiesUnderYourControl,
            Trigger::DiesToYourGraveyard => TriggerSpec::DiesToYourGraveyard,
            Trigger::DealtCombatDamage(o) => TriggerSpec::DealtCombatDamage(self.trigger_obj(o)),
            Trigger::DealsDamage { obj, to, combat } => TriggerSpec::DealsDamage {
                what: self.trigger_obj(obj),
                to: *to,
                combat: *combat,
            },
            Trigger::DealsDamageTo { obj, filter } => TriggerSpec::DealsDamageTo {
                what: self.trigger_obj(obj),
                filter: self.filter(filter),
            },
            Trigger::CastsFiltered {
                whose,
                filter,
                from,
            } => TriggerSpec::CastsFiltered {
                whose: *whose,
                filter: self.filter(filter),
                from: *from,
            },
            Trigger::Cycles {
                this,
                another,
                or_discard,
            } => TriggerSpec::Cycles {
                this: *this,
                another: *another,
                or_discard: *or_discard,
            },
            Trigger::CastThis { or_cycle: false } => TriggerSpec::CastThis,
            Trigger::Next(inner) => TriggerSpec::Next(Box::new(self.trigger(inner))),
            Trigger::Batch(inner) => TriggerSpec::Batch(Box::new(self.trigger(inner))),
            Trigger::Each(inner) => TriggerSpec::Each(Box::new(self.trigger(inner))),
            Trigger::OnNextTurn(inner) => TriggerSpec::OnNextTurn(Box::new(self.trigger(inner))),
            Trigger::Sacrifices(f) => TriggerSpec::Sacrifices(self.filter(f)),
            Trigger::CastThis { or_cycle: true } => TriggerSpec::Either(Box::new((
                TriggerSpec::CastThis,
                TriggerSpec::Cycles {
                    this: true,
                    another: false,
                    or_discard: false,
                },
            ))),
            Trigger::CastsNth { whose, nth } => TriggerSpec::CastsNth {
                whose: *whose,
                nth: *nth,
            },
            Trigger::EntersBatch(f) => TriggerSpec::EntersBatch(self.filter(f)),
            Trigger::LeavesBatch { filter, dies } => TriggerSpec::LeavesBatch {
                filter: self.filter(filter),
                dies: *dies,
                power: self
                    .card
                    .counts
                    .iter()
                    .any(|c| c.expr == crate::ast::CountExpr::BatchPower),
            },
            Trigger::Draws {
                whose,
                except_first,
                enchanted,
                only_first,
            } => TriggerSpec::Draws {
                whose: *whose,
                except_first: *except_first,
                enchanted: *enchanted,
                only_first: *only_first,
            },
            Trigger::DiscardsThis => TriggerSpec::DiscardsThis,
            Trigger::DiscardedByOpponent => TriggerSpec::DiscardedByOpponent,
            Trigger::Discards { whose, filter } => TriggerSpec::Discards {
                whose: *whose,
                filter: self.filter(filter),
            },
            Trigger::LeavesGraveyard(f) => TriggerSpec::LeavesGraveyard(self.filter(f)),
            Trigger::PutIntoGraveyard(f) => TriggerSpec::PutIntoGraveyard(self.filter(f)),
            Trigger::PutIntoGraveyardFromBattlefield(f) => {
                TriggerSpec::PutIntoGraveyardFromBattlefield(self.filter(f))
            }
            Trigger::EntersFromGraveyard(f) => TriggerSpec::EntersFromGraveyard(self.filter(f)),
            Trigger::EntersFrom { obj, zone, yours } => TriggerSpec::EntersFrom {
                what: self.trigger_obj(obj),
                zone: *zone,
                yours: *yours,
            },
            Trigger::Expends(n) => TriggerSpec::Expends(*n),
            Trigger::CollectsEvidence => TriggerSpec::CollectsEvidence { whose: Who::You },
            Trigger::ManifestsDread => TriggerSpec::ManifestsDread { whose: Who::You },
            Trigger::GivesGift => TriggerSpec::GivesGift { whose: Who::You },
            Trigger::Discovers => TriggerSpec::Discovers { whose: Who::You },
            Trigger::SolvesCase => TriggerSpec::SolvesCase { whose: Who::You },
            Trigger::Forages => TriggerSpec::Forages { whose: Who::You },
            Trigger::FacesDilemma => TriggerSpec::FacesDilemma { whose: Who::You },
            Trigger::Searches { whose } => TriggerSpec::Searches { whose: *whose },
            Trigger::PlaysLand {
                whose,
                from,
                or_cast,
                ..
            } => {
                let land = TriggerSpec::PlaysLand {
                    whose: *whose,
                    from: *from,
                };
                if *or_cast {
                    TriggerSpec::Either(Box::new((
                        land,
                        TriggerSpec::CastsFiltered {
                            whose: *whose,
                            filter: ObjFilter::default(),
                            from: *from,
                        },
                    )))
                } else {
                    land
                }
            }
            Trigger::CastsNotOwned { whose } => TriggerSpec::CastsNotOwned { whose: *whose },
            Trigger::UntapsDuringUntapStep => {
                TriggerSpec::Batch(Box::new(TriggerSpec::UntapsDuringUntapStep))
            }
            Trigger::PlayerDealtDamage {
                enchanted, combat, ..
            } => TriggerSpec::PlayerDealtDamage {
                enchanted: *enchanted,
                combat: *combat,
            },
            Trigger::CreaturesDealDamage(f) => TriggerSpec::CreaturesDealDamage(self.filter(f)),
            Trigger::CreaturesDealCombatDamage(f) => {
                TriggerSpec::CreaturesDealCombatDamage(self.filter(f))
            }
            Trigger::NoncombatDamageEqualToughness => TriggerSpec::NoncombatDamageEqualToughness,
            Trigger::SingleTargetSpellDamage => TriggerSpec::SingleTargetSpellDamage,
            Trigger::OpponentsCreaturesExcessNoncombat => {
                TriggerSpec::OpponentsCreaturesExcessNoncombat
            }
            Trigger::OpponentsDealtCombatDamage { your_turn } => {
                TriggerSpec::OpponentsDealtCombatDamage {
                    your_turn: *your_turn,
                }
            }
            Trigger::OpponentDealtDamage => TriggerSpec::OpponentDealtDamage,
            Trigger::NoncombatDamageToOpponent { yours, batch } => {
                TriggerSpec::NoncombatDamageToOpponent {
                    yours: *yours,
                    batch: *batch,
                }
            }
            Trigger::CommitsCrime { your_turn } => TriggerSpec::CommitsCrime {
                your_turn: *your_turn,
            },
            Trigger::OpponentGainsControl => TriggerSpec::OpponentGainsControl,
            Trigger::LosesControl(o) => TriggerSpec::YouLoseControl(self.trigger_obj(o)),
            Trigger::YouTurnFaceUp => TriggerSpec::TurnedFaceUp(self.trigger_obj(
                &crate::ast::TriggerObj::Filter(Filter {
                    who: Some(Who::You),
                    ..Filter::default()
                }),
            )),
            Trigger::DiscardsBatch { whose } => TriggerSpec::DiscardsBatch { whose: *whose },
            Trigger::SacrificesBatch(f) => TriggerSpec::SacrificesBatch(self.filter(f)),
            Trigger::AttacksWithOthers {
                filter,
                min,
                another,
            } => TriggerSpec::AttacksWithOthers {
                filter: self.filter(filter),
                min: *min,
                another: *another,
            },
            Trigger::AttacksWithFilter {
                filter,
                player,
                min,
                planeswalkers,
            } => TriggerSpec::AttacksWithFilter {
                planeswalkers: *planeswalkers,
                // "you attack with one or more Faeries": your Faeries (the
                // engine reads whose from the filter).
                filter: {
                    let f = self.filter(filter);
                    if f.who.is_none() { f.who(Who::You) } else { f }
                },
                player: *player,
                min: *min,
            },
            Trigger::PlayersAttacked { whose, each } => TriggerSpec::PlayersAttacked {
                whose: *whose,
                each: *each,
            },
            Trigger::GainsOrLosesLife { your_turn } => TriggerSpec::GainsOrLosesLife {
                your_turn: *your_turn,
            },
            Trigger::ScriesOrSurveils => TriggerSpec::ScriesOrSurveils,
            Trigger::Scries => TriggerSpec::Scries,
            Trigger::SourceDealsDamage {
                from, to, combat, ..
            } => TriggerSpec::SourceDealsDamage {
                from: self.filter(from),
                to: *to,
                combat: *combat,
            },
            Trigger::YouOrYoursTargeted {
                whose,
                and_or,
                another,
            } => TriggerSpec::YouOrYoursTargeted {
                whose: *whose,
                and_or: *and_or,
                another: *another,
            },
            Trigger::PermanentTransforms { what, into } => TriggerSpec::PermanentTransforms {
                what: self.trigger_obj(what),
                into: into.as_ref().map(|f| Box::new(self.filter(f))),
            },
            Trigger::CountersSpell { whose } => TriggerSpec::CountersSpell { whose: *whose },
            Trigger::YouTargeted { whose, spells } => TriggerSpec::YouTargeted {
                whose: *whose,
                spells: *spells,
            },
            Trigger::ThisToHandFromGraveyard => TriggerSpec::ThisToHandFromGraveyard,
            Trigger::ThisToGraveyardFrom { from, named } => TriggerSpec::ThisToGraveyardFrom {
                from: *from,
                named: *named,
            },
            Trigger::PutIntoGraveyardFrom {
                filter,
                whose,
                from,
            } => TriggerSpec::PutIntoGraveyardFrom {
                filter: self.filter(filter),
                whose: *whose,
                from: *from,
            },
            Trigger::PutIntoExile {
                battlefield,
                graveyard,
                cards,
            } => TriggerSpec::PutIntoExile {
                battlefield: battlefield.as_ref().map(|f| self.filter(f)),
                graveyard: graveyard.as_ref().map(|f| self.filter(f)),
                cards: *cards,
            },
            Trigger::ThisAttachment { attached } => TriggerSpec::ThisAttachment {
                attached: *attached,
            },
            Trigger::AttacksYou { obj, planeswalkers } => TriggerSpec::AttacksYou {
                what: self.trigger_obj(obj),
                planeswalkers: *planeswalkers,
            },
            Trigger::Acts { action, whose } => TriggerSpec::Acts {
                action: *action,
                whose: *whose,
            },
            Trigger::Explores(o, land) => TriggerSpec::Explores(self.trigger_obj(o), *land),
            Trigger::CrewsOrSaddles(o) => TriggerSpec::CrewsOrSaddles(self.trigger_obj(o)),
            Trigger::Crews(o) => TriggerSpec::Crews(self.trigger_obj(o)),
            Trigger::BecomesSaddled(o) => TriggerSpec::BecomesSaddled(self.trigger_obj(o)),
            Trigger::YouTap(f) => TriggerSpec::YouTap(self.filter(f)),
            Trigger::ActivatesOf {
                whose,
                sub,
                loyalty,
                planeswalker,
            } => TriggerSpec::ActivatesOfSubtype {
                whose: *whose,
                sub: self.pool.subtype(sub),
                loyalty: *loyalty,
                planeswalker: *planeswalker,
            },
            Trigger::Activates { whose, kind } => TriggerSpec::Activates {
                whose: *whose,
                kind: *kind,
            },
            Trigger::Transforms => TriggerSpec::Transforms,
            Trigger::AttackTriggersAbility => TriggerSpec::AttackTriggersAbility,
            Trigger::ChosenLeaves => TriggerSpec::ChosenLeaves,
            Trigger::Or { first, second, .. } => {
                TriggerSpec::Either(Box::new((self.trigger(first), self.trigger(second))))
            }
            Trigger::Either(a, b) | Trigger::EitherOr(a, b) => {
                TriggerSpec::Either(Box::new((self.trigger(a), self.trigger(b))))
            }
        }
    }

    fn affects(&mut self, a: &Affects) -> CoreAffects {
        match a {
            Affects::Any => CoreAffects::Any,
            Affects::This => CoreAffects::This,
            Affects::You => CoreAffects::You,
            Affects::Players(w) => CoreAffects::Players(*w),
            Affects::Objects(f) => CoreAffects::Objects(self.filter(f)),
            Affects::YouAnd(f) | Affects::YouAndOr(f) | Affects::YouOr(f) => {
                CoreAffects::YouAnd(self.filter(f))
            }
            Affects::OpponentsAnd(f) => CoreAffects::OpponentsAnd(self.filter(f)),
            // A variable group: its targets to the end of the list.
            Affects::Target(i) if Some(*i) == self.many => CoreAffects::Targets(
                u8::try_from(target_index(self.tmap, *i)).unwrap_or(u8::MAX),
                u8::MAX,
            ),
            Affects::Target(i) | Affects::ThatTarget(i) => {
                CoreAffects::Target(target_index(self.tmap, *i))
            }
            Affects::Targets(a, n) => CoreAffects::Targets(
                u8::try_from(target_index(self.tmap, *a)).unwrap_or(u8::MAX),
                u8::try_from(*n).unwrap_or(u8::MAX),
            ),
            Affects::OtherThanTarget(f, i) => {
                CoreAffects::OtherThanTarget(self.filter(f), target_index(self.tmap, *i))
            }
            Affects::Chosen(f) => CoreAffects::Chosen(self.filter(f)),
            Affects::DamagedThisWay | Affects::PermanentDamagedThisWay => {
                CoreAffects::DamagedThisWay
            }
            Affects::DamagedByThis => CoreAffects::PermanentsDamagedThisWay,
            Affects::ThatPlayerAnd => CoreAffects::TriggerPlayerAnd,
            Affects::Except(f) => CoreAffects::Except(self.filter(f)),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per replaced event
    fn replacement(&mut self, r: &Replacement) -> Result<ReplacementAbility, CompileError> {
        let replaces = match &r.event {
            Replaces::Damage {
                from, to, combat, ..
            } => CoreReplaces::Damage {
                from: from.as_ref().map(|f| self.affects(f)),
                to: self.affects(to),
                combat: *combat,
            },
            Replaces::DamageToAndBy { what, combat } => CoreReplaces::DamageToAndBy {
                what: self.affects(what),
                combat: *combat,
            },
            Replaces::GainLife { whose } => CoreReplaces::GainLife { whose: *whose },
            Replaces::GainLifeByOwn => CoreReplaces::GainLifeByOwn,
            Replaces::LoseLife { whose, .. } => CoreReplaces::LoseLife { whose: *whose },
            Replaces::Draw {
                whose,
                library_empty,
                except_first,
                target,
            } => CoreReplaces::Draw {
                whose: *whose,
                library_empty: *library_empty,
                except_first: *except_first,
                target: *target,
            },
            Replaces::DrawMany { whose } => CoreReplaces::DrawMany { whose: *whose },
            Replaces::Mill { whose } => CoreReplaces::Mill { whose: *whose },
            Replaces::Connive { what } => CoreReplaces::Connive {
                what: self.filter(what),
            },
            Replaces::Explore { what } => CoreReplaces::Explore {
                what: self.filter(what),
            },
            Replaces::ToGraveyard {
                whose,
                from_battlefield,
                tokens,
                not_yours,
                enchanted,
            } => CoreReplaces::ToGraveyard {
                whose: *whose,
                from_battlefield: *from_battlefield,
                tokens: *tokens && *whose != Who::Any,
                not_yours: *not_yours,
                enchanted: *enchanted,
            },
            Replaces::ThisToGraveyard => CoreReplaces::ThisToGraveyard,
            Replaces::FlipCoins => CoreReplaces::FlipCoins,
            Replaces::Proliferate => CoreReplaces::Proliferate,
            Replaces::BeginExtraTurn => CoreReplaces::BeginExtraTurn,
            Replaces::FilteredToGraveyard(f) => CoreReplaces::FilteredToGraveyard {
                filter: self.filter(f),
            },
            Replaces::CreateTokens {
                creature,
                effect,
                artifact,
                you,
                treasure,
            } => CoreReplaces::CreateTokens {
                creature: *creature,
                effect: *effect,
                artifact: *artifact,
                you: *you,
                treasure: *treasure,
            },
            Replaces::PlusCounters { on, you, .. } => CoreReplaces::PlusCounters {
                on: self.filter(on),
                you: *you,
            },
            Replaces::TappedForMana { what } => CoreReplaces::TappedForMana {
                what: self.filter(what),
            },
            Replaces::AnyCounters { on, by, kind } => CoreReplaces::AnyCounters {
                kind: *kind,
                on: self.filter(on),
                by: *by,
            },
            Replaces::Dies { to } => CoreReplaces::Dies {
                to: self.affects(to),
            },
            Replaces::Destroy { to } => CoreReplaces::Destroy {
                to: self.affects(to),
            },
            Replaces::Enters => CoreReplaces::Enters,
            Replaces::OthersEnter { what, .. } => CoreReplaces::OthersEnter {
                what: self.filter(what),
            },
            Replaces::EntersUncast(what) => CoreReplaces::EntersUncast {
                what: self.filter(what),
            },
        };
        let mut replacement = r.outcome;
        {
            use antikythera_core::card::Replacement as O;
            let ok = match replacement {
                O::TripleToThat | O::PreventAllBut(_) | O::PreventHalfUp => {
                    matches!(replaces, CoreReplaces::Damage { .. })
                }
                // "they put half that many of each of those kinds of
                // counters ..., rounded down" (Vorinclex): an opponent's.
                O::HalfDown => matches!(
                    replaces,
                    CoreReplaces::Damage { .. }
                        | CoreReplaces::AnyCounters {
                            by: antikythera_core::card::CountersBy::OpponentsOrPlayers,
                            ..
                        }
                ),
                O::DamageInstead => {
                    matches!(
                        replaces,
                        CoreReplaces::Damage { .. } | CoreReplaces::Destroy { .. }
                    ) && !r.then.is_empty()
                }
                O::LoseInstead => matches!(
                    replaces,
                    CoreReplaces::GainLife { .. } | CoreReplaces::GainLifeByOwn
                ),
                _ if matches!(replaces, CoreReplaces::GainLifeByOwn) => false,
                O::StealDraw | O::DrawEffects { .. } => {
                    matches!(replaces, CoreReplaces::Draw { .. })
                }
                O::Instead(_) => {
                    !matches!(replaces, CoreReplaces::EntersUncast { .. })
                        || replacement == O::Instead(antikythera_core::state::Zone::Exile)
                }
                _ if matches!(replaces, CoreReplaces::EntersUncast { .. }) => false,
                O::Triple => matches!(
                    replaces,
                    CoreReplaces::Damage { .. }
                        | CoreReplaces::CreateTokens { .. }
                        | CoreReplaces::TappedForMana { .. }
                ),
                _ => true,
            };
            if !ok {
                return self.err("this replacement outcome doesn't apply to this event");
            }
        }
        if let antikythera_core::card::Replacement::PlusToken { token, .. }
        | antikythera_core::card::Replacement::TokensInstead { token } = &mut replacement
        {
            let name = r.token.as_deref().unwrap_or_default();
            let Some(t) = self.pool.lookup(name) else {
                return self.err(format!("unknown token \"{name}\""));
            };
            *token = t;
        }
        // `may` is printed by the prevention ("you may prevent X of that
        // damage") and draw ("you may instead ...") forms only.
        if r.may
            && !matches!(
                replacement,
                antikythera_core::card::Replacement::PreventNext(_)
                    | antikythera_core::card::Replacement::DrawEffects { late: false }
            )
        {
            return self.err("`may` applies to `prevent next` and `effects` replacements only");
        }
        Ok(ReplacementAbility {
            replaces,
            replacement,
            then: self.sentences(&r.then)?,
            condition: None,
            joined: matches!(
                r.wording,
                crate::ast::ThenWording::Joined | crate::ast::ThenWording::JoinedCard
            ),
            may: r.may,
        })
    }

    /// A quoted ability naming its granter (`granter`, CR 113.2c): only one
    /// an Aura or Equipment grants what it is attached to (the engine
    /// finds the granters among the attachments), with no other chosen
    /// cost (the activation's choice carries the granter), and `granter`
    /// only where the engine reads it (`Effect::names_granter`).
    fn check_granter(&self, def: &AbilityDef) -> Result<(), CompileError> {
        let named = def.names_granter();
        if named && !self.granting {
            return self.err("`granter` only in a quoted ability of `static enchanted: ...`");
        }
        if let AbilityDef::Activated(a) = def
            && named
            && (matches!(a.cost.sacrifice, Some(CoreSacCost::Filter(_)))
                || a.cost.discard > 0
                || a.cost.discard_x)
        {
            return self.err("an ability naming its `granter` can't also have a chosen cost");
        }
        if !named && format!("{def:?}").contains("Granter") {
            return self.err("`granter` isn't supported in this effect");
        }
        Ok(())
    }

    /// A modification, registering a granted ability ("has \"...\"").
    fn modification_or_grant(&mut self, m: &Mod) -> Result<Modification, CompileError> {
        if let Mod::AddAbility(a) = m {
            let def = self.ability(a)?;
            self.check_granter(&def)?;
            // A granted static ability exists from layer 6 on (the grant's
            // layer): what it does in an earlier layer is never applied.
            if let AbilityDef::Static(sa) = &def
                && sa
                    .parts
                    .iter()
                    .any(|p| p.layer() < antikythera_core::card::Layer::L6Ability)
            {
                return self.err(
                    "a granted static ability can only change abilities, power, and toughness",
                );
            }
            // A player-level static ability ("You can't lose the game",
            // Cloudsteel Kirin) is found on the permanents whose printed
            // card has one (`has_player_static`): granted, it would do
            // nothing.
            // A static ability's grant of one (Cloudsteel Kirin) is
            // looked for (`CardPool::static_player_grants`); an effect's
            // is counted as it resolves.
            if matches!(def, AbilityDef::TriggerAgain { .. }) {
                return self.err(
                    "a player-level static ability (`you can't lose the game`, `trigger never ...`) can't be granted",
                );
            }
            return Ok(Modification::AddAbility(self.pool.register_ability(def)));
        }
        let out = self.modification(m);
        // A count only a resolving effect has (its targets, what it did)
        // would read 0 here (`CountExpr::in_static`).
        if let Modification::ModifyPtPer { count, .. } | Modification::CdaPt { count, .. } = &out
            && !count.in_static()
        {
            return self.err(
                "a static ability can't use this count: it exists only while an effect resolves",
            );
        }
        Ok(out)
    }

    #[allow(clippy::too_many_lines)] // one arm per modification
    fn modification(&mut self, m: &Mod) -> Modification {
        match m {
            Mod::AddAbility(_) => unreachable!("compiled by modification_or_grant"),
            Mod::ModifyPtPer {
                power,
                toughness,
                count,
            } => {
                let expr = match count {
                    antikythera_core::card::Num::Count(i) => self
                        .card
                        .counts
                        .get(usize::from(*i))
                        .map(|c| c.expr.clone()),
                    _ => None,
                };
                match expr {
                    Some(e) => Modification::ModifyPtPer {
                        power: *power,
                        toughness: *toughness,
                        count: self.count_expr(&e),
                    },
                    None => Modification::ModifyPt {
                        power: *power,
                        toughness: *toughness,
                    },
                }
            }
            Mod::AddTypes(t) => Modification::AddTypes(TypeSet::of(t.iter().copied())),
            Mod::AddLandType(c) => Modification::AddLandType(*c),
            Mod::SetLandType(c) => Modification::SetLandType(*c),
            // A static ability compiles the rest (`Ability::Static`).
            Mod::SetLandTypes(lands) => {
                Modification::SetLandType(lands.first().copied().unwrap_or(Color::Green))
            }
            Mod::ChosenLandType => Modification::ChosenLandType,
            Mod::AddChosenType { .. } => Modification::AddChosenType,
            Mod::AddSubtype(s) => Modification::AddSubtype(self.pool.subtype(s)),
            Mod::AddSupertype(s) => Modification::AddSupertype(*s),
            Mod::SetName(n) => Modification::SetName(self.pool.name_id(n)),
            Mod::SetSubtype(s) => Modification::SetCreatureType(self.pool.subtype(s)),
            // A static ability compiles all five (`Ability::Static`).
            Mod::AddAllLandTypes => Modification::AddLandType(Color::White),
            Mod::Control => Modification::Control,
            Mod::AddColors(c) => Modification::AddColors(ColorSet::of(c.iter().copied())),
            Mod::SetColors(c) => Modification::SetColors(ColorSet::of(c.iter().copied())),
            Mod::AddKeywords(k) => Modification::AddKeywords(KeywordSet::of(k.iter().copied())),
            Mod::LosesKeywords(k) => {
                Modification::RemoveKeywords(KeywordSet::of(k.iter().copied()))
            }
            Mod::CantHaveKeywords(k) => {
                Modification::CantHaveKeywords(KeywordSet::of(k.iter().copied()))
            }
            Mod::RemoveAllAbilities => Modification::RemoveAllAbilities,
            Mod::RemoveAllButManaAbilities => Modification::RemoveAllButManaAbilities,
            // The card is marked as goading too (`Builder::goads`).
            Mod::Goaded => Modification::AddKeywords(
                KeywordSet::NONE.with(antikythera_core::card::Keyword::MustAttack),
            ),
            Mod::AllCreatureTypes { .. } => Modification::AllCreatureTypes,
            Mod::OffBattlefieldToo => Modification::OffBattlefieldToo,
            Mod::NoCreatureTypes => Modification::NoCreatureTypes,
            Mod::NoLandTypes => Modification::NoLandTypes,
            Mod::SetTypes(t) => Modification::SetTypes(TypeSet::of(t.iter().copied())),
            Mod::RemoveTypes(t) => Modification::RemoveTypes(TypeSet::of(t.iter().copied())),
            Mod::NotLegendary => {
                Modification::RemoveSupertype(antikythera_core::card::Supertype::Legendary)
            }
            Mod::SetPt { power, toughness } => Modification::SetPt {
                power: *power,
                toughness: *toughness,
            },
            Mod::ModifyPt { power, toughness } | Mod::ModifyPtAdditional { power, toughness } => {
                Modification::ModifyPt {
                    power: *power,
                    toughness: *toughness,
                }
            }
            Mod::SwitchPt => Modification::SwitchPt,
            Mod::CdaColors(c) => Modification::CdaColors(ColorSet::of(c.iter().copied())),
            Mod::ChosenColor => Modification::ChosenColor,
            Mod::ProtectionFromChosen => Modification::ProtectionFromChosen,
            // Protection from even and from odd mana values (CR 702.16;
            // judged by the source's printed mana value, X as 0).
            Mod::ProtectionFromChosenQuality => {
                Modification::ProtectionFromChosenParity([false, true].map(|odd| {
                    self.pool.register_ability(AbilityDef::Protection(
                        antikythera_core::card::ObjFilter {
                            mana_value: Some((
                                if odd {
                                    antikythera_core::card::Cmp::Odd
                                } else {
                                    antikythera_core::card::Cmp::Even
                                },
                                0,
                            )),
                            ..antikythera_core::card::ObjFilter::default()
                        },
                    ))
                }))
            }
            Mod::ProtectionFromColorsYouControl => Modification::ProtectionFromColorsYouControl,
            Mod::ActivatedOf {
                from,
                except_mana: true,
                ..
            } => Modification::AddNonmanaActivatedOf(Box::new(self.count_expr(from))),
            Mod::ActivatedOf { from, .. } => {
                Modification::AddActivatedOf(Box::new(self.count_expr(from)))
            }
            // Set in layer 7b like a granted "power is equal to ..." (CR
            // 604.3a, 613.4b), counted for the static's controller.
            Mod::BaseCount { count, .. } => Modification::CdaPt {
                count: self.count_expr(count),
                sets: antikythera_core::card::CdaSets::Both,
                plus_toughness: 0,
                granted: true,
            },
            Mod::CdaPt {
                count,
                sets,
                plus_toughness,
                noun: _,
            } => Modification::CdaPt {
                count: self.count_expr(count),
                sets: *sets,
                plus_toughness: *plus_toughness,
                granted: false,
            },
        }
    }

    /// CR 702.165a: "When this creature enters, put N +1/+1 counters on
    /// target creature. If that's another creature, it gains the following
    /// abilities until end of turn." The following abilities are those
    /// written after the `backup` line (CR 702.165b: printed below it).
    fn backup(&mut self, a: &Ability, n: u32) -> Result<AbilityDef, CompileError> {
        let card = self.card;
        let at = card
            .abilities
            .iter()
            .position(|x| std::ptr::eq(x, a))
            .map_or(card.abilities.len(), |i| i + 1);
        let mut keywords = KeywordSet::NONE;
        let mut grants = Vec::new();
        for x in &card.abilities[at..] {
            match x {
                Ability::Keyword(k) => keywords = keywords.with(*k),
                other => {
                    let def = self.granted_ability(other)?;
                    let id = self.pool.register_ability(def);
                    grants.push(CoreEffect::GrantAbility {
                        ability: id,
                        to: CoreRecipient::Target(0),
                    });
                }
            }
        }
        if keywords != KeywordSet::NONE {
            grants.insert(
                0,
                CoreEffect::Grant {
                    keywords,
                    to: CoreRecipient::Target(0),
                },
            );
        }
        let mut effects = vec![CoreEffect::AddCounters {
            kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
            count: Num::N(n),
            to: CoreRecipient::Target(0),
        }];
        if !grants.is_empty() {
            effects.push(CoreEffect::IfTarget {
                n: 0,
                filter: Box::new(ObjFilter {
                    relation: Relation::Other,
                    ..ObjFilter::default()
                }),
                then: grants,
                negated: false,
                last_known: false,
            });
        }
        Ok(AbilityDef::Triggered(TriggeredAbility {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::Enters(CoreTriggerObj::This),
            condition: None,
            targets: vec![TargetSpec::Creature],
            effects,
        }))
    }

    /// A keyword's activated ability, compiled directly (ninjutsu from the
    /// hand; scavenge, embalm, eternalize from the graveyard as a sorcery).
    fn keyword_ability(
        &mut self,
        a: &Ability,
        cost: CoreCost,
        targets: Vec<TargetSpec>,
        effects: Vec<CoreEffect>,
        keyword: Option<antikythera_core::card::ActivatedKeyword>,
    ) -> AbilityDef {
        let from_hand = keyword.is_some();
        AbilityDef::Activated(ActivatedAbility {
            counted: false,
            from_graveyard: cost.exile_self,
            from_exile: false,
            sorcery_speed: cost.exile_self,
            cost,
            targets,
            effects,
            per_turn: 0,
            conditions: Vec::new(),
            once_ever: false,
            activators: None,
            from_hand,
            cycling: false,
            keyword,
            reduction: None,
            text: render::ability_text(self.card, a, self.lookup),
        })
    }

    /// An ability granted by an effect ("That permanent gains haste,
    /// \"When ...,\" and \"At ...\""): compiled without disturbing the
    /// enclosing ability's target map, so the effects after it still name
    /// what the ones before it did (Terminal Velocity's third clause lost
    /// its recipient).
    fn granted_ability(&mut self, a: &Ability) -> Result<AbilityDef, CompileError> {
        // A granted state trigger is checked from the time it is granted
        // (`GameState::granted_state_triggers`; Olivia, Crimson Bride).
        self.nested(|c| c.ability(a))
    }

    /// Something compiled inside an ability (a granted ability, a backup
    /// grant, a reflexive ability's targets, a delayed ability's effects,
    /// a mode list among other effects) that sets the target map, the
    /// variable group, or the created-token flag for itself: the enclosing
    /// ability's are put back after it, so the effects after it still name
    /// what the ones before it did.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = (self.tmap, self.many, self.created_tokens);
        let out = f(self);
        (self.tmap, self.many, self.created_tokens) = saved;
        out
    }

    fn ability(&mut self, a: &Ability) -> Result<AbilityDef, CompileError> {
        // "If you won" reads the clash a "Whenever you clash" ability
        // triggered on (CR 701.23); nothing else has one.
        let effects = match a {
            Ability::Triggered {
                trigger:
                    Trigger::Acts {
                        action:
                            antikythera_core::card::KeywordAction::Clash
                            | antikythera_core::card::KeywordAction::ClashWon,
                        ..
                    },
                ..
            } => None,
            Ability::Triggered { effects, .. } | Ability::Spell { effects, .. } => Some(effects),
            _ => None,
        };
        if effects.is_some_and(|es| {
            es.iter()
                .flat_map(|s| s.effects.iter())
                .any(|e| matches!(e, crate::ast::Effect::IfCondition(StaticCond::WonClash, ..)))
        }) {
            return self.err("`if you won` follows only `whenever you clash`");
        }
        let def = self.ability_def(a)?;
        // A static ability's condition is judged by the layers
        // (`layers::condition_holds`), which have no resolving effect, no
        // "they", no triggering object, and no attackers to read: such a
        // condition would never hold there, and a resolution-only count
        // would read 0.
        if let AbilityDef::Static(sa) = &def
            && let Some(c) = &sa.condition
            && let Some(why) = static_refusal(c)
        {
            return self.err(why);
        }
        Ok(def)
    }

    #[allow(clippy::too_many_lines)] // one arm per ability kind
    fn ability_def(&mut self, a: &Ability) -> Result<AbilityDef, CompileError> {
        self.many = None;
        self.tmap = TargetMap::default();
        self.created_tokens = false;
        Ok(match a {
            Ability::Keyword(_) => return self.err("a keyword is not an ability definition"),
            Ability::LevelBand { .. } => {
                return self.err("a level symbol is not an ability definition");
            }
            Ability::DeckAnyNumber | Ability::DeckUpTo(_) | Ability::Companion(_) => {
                return self.err("a deck-building rule is not an ability");
            }
            Ability::KeepsDamage => {
                return self.err("\"damage isn't removed\" is a property of the card");
            }
            Ability::BecomesChoice { .. } => {
                return self.err("`becomes choice` is a card's ability, not a granted one");
            }
            Ability::Uncounterable | Ability::UncounterableIf { .. } => {
                return self.err("\"can't be countered\" is a property of the spell");
            }
            Ability::XMaxPlayers => {
                return self.err("a cap on X is a property of the spell");
            }
            Ability::Uncopyable => {
                return self.err("\"can't be copied\" is a property of the spell");
            }
            Ability::CastTargetTapped { .. } => {
                return self.err("a cast-time target rule is a property of the spell");
            }
            Ability::AsTransforms(_) => {
                return self.err("`as this transforms` is a face's ability, not a granted one");
            }
            Ability::EquipDiscount { .. } => {
                return self.err("an equip discount is a property of the card");
            }
            Ability::AuraStays => {
                return self.err("`protection doesn't remove this` is not an ability");
            }
            Ability::TwoPlayer(_) => {
                return self.err("a two-player line is a card's, not a granted ability");
            }
            Ability::Mana(m) => {
                // One ability per choice; `Ability::Mana` with several
                // choices is split by the caller through `abilities()`.
                match m.as_slice() {
                    [one] => AbilityDef::TapForMana(*one),
                    _ => return self.err("a `mana` line with several choices must be split"),
                }
            }
            Ability::SacMana(m) => AbilityDef::SacForMana(*m),
            Ability::RestrictedMana { mana, restriction } => match mana.as_slice() {
                [one] => AbilityDef::RestrictedMana {
                    mana: *one,
                    restriction: self.mana_restriction(restriction),
                },
                _ => {
                    return self.err("a restricted `mana` line with several choices must be split");
                }
            },
            Ability::XManaColor(c) => AbilityDef::XManaColor(*c),
            Ability::SpendOnlyFrom { from, this_way } => AbilityDef::SpendOnlyFrom {
                from: Box::new(self.filter(from)),
                this_way: *this_way,
            },
            Ability::Enchant(t) => AbilityDef::Enchant(self.target(t)),
            Ability::Spell { targets, effects } => AbilityDef::Spell {
                targets: {
                    let ts = self.targets(targets, effects);
                    self.tmap.spell = true;
                    self.tmap.kicked = self.card.kicked_drops;
                    self.tmap.they_target = chooses_player_first(targets, effects);
                    ts
                },
                effects: {
                    let es = self.sentences(effects)?;
                    // "copy that spell" is a triggering spell's, and a
                    // spell has no trigger: it would copy nothing
                    // (w28-rules-05, Odds // Ends writes `copy that
                    // target 1`).
                    if es
                        .iter()
                        .any(|e| format!("{e:?}").contains("CopySpells { what: TriggeringObject"))
                    {
                        return self.err(
                            "`copy that spell` in a spell's own text copies nothing (a spell has no triggering spell): name the spell as `that target N`",
                        );
                    }
                    es
                },
            },
            // CR 702.42a: entwined, every mode.
            Ability::Modal(modes) => AbilityDef::Modal(
                self.modes(
                    modes,
                    self.card
                        .abilities
                        .iter()
                        .any(|a| {
                            matches!(
                                a,
                                Ability::Mechanic(
                                    Mechanic::Entwine(_)
                                        | Mechanic::KeywordCost(crate::ast::CostKeyword::Entwine, _)
                                )
                            )
                        }),
                    false,
                )?,
            ),
            Ability::ModalBoth(modes) => AbilityDef::Modal(self.modes(modes, true, false)?),
            // CR 702.42a: entwining a "choose two" spell chooses every
            // mode, which the pairs can't hold (Kaya's Guile).
            Ability::ModalTwo(_)
                if self
                    .card
                    .abilities
                    .iter()
                    .any(|a| {
                            matches!(
                                a,
                                Ability::Mechanic(
                                    Mechanic::Entwine(_)
                                        | Mechanic::KeywordCost(crate::ast::CostKeyword::Entwine, _)
                                )
                            )
                        }) =>
            {
                return self.err("`choose two` with entwine: the entwined set of every mode isn't supported");
            }
            Ability::ModalTwo(modes) => AbilityDef::Modal(self.modes(modes, false, true)?),
            Ability::ModalOf(head, modes) => AbilityDef::Modal(self.head_modes(*head, modes)?),
            // "Choose one. If ..., you may choose two instead." (Flame of
            // Anor): the single modes, then the pairs (the larger choices,
            // offered while the condition holds).
            Ability::ModalIf {
                two: true, modes, ..
            } => {
                // The chosen mode is kept in three bits (`CastInfo`): three
                // singles and three pairs.
                if modes.len() != 3 || modes.iter().any(|m| m.name.is_some()) {
                    return self.err("`choose one or two if` takes three unnamed modes");
                }
                let mut out = self.modes(modes, false, false)?;
                out.extend(self.modes(modes, false, true)?);
                AbilityDef::Modal(out)
            }
            Ability::ModalIf {
                more: false, modes, ..
            } => {
                if modes.len() != 2 {
                    return self.err("`choose one or both if` takes two modes");
                }
                AbilityDef::Modal(self.modes(modes, true, false)?)
            }
            Ability::ModalIf {
                more: true, modes, ..
            } => AbilityDef::Modal(self.head_modes(crate::ast::ModeHead::OneOrMore, modes)?),
            Ability::Spree(modes) => AbilityDef::Modal(self.spree_modes(modes)?),
            Ability::Tiered(modes) => {
                let singles: Vec<crate::ast::Mode> = modes.iter().map(|(_, m)| m.clone()).collect();
                AbilityDef::Modal(self.modes(&singles, false, false)?)
            }
            Ability::Pawprint { limit, modes } => {
                AbilityDef::Modal(self.pawprint_modes(*limit, modes)?)
            }
            Ability::Activated { cost, .. } if cost.discard_x => {
                return self.err("`discard X cards` is only a spell's additional cost");
            }
            // The first of the two equip abilities; the card's ability list
            // gets the second (`equip_or_second`).
            // The first of the two activated abilities; the card's ability
            // list gets the second.
            Ability::ActivatedOr {
                cost,
                targets,
                effects,
                ..
            } => {
                return self.ability(&Ability::Activated {
                    cost: cost.clone(),
                    targets: targets.clone(),
                    effects: effects.clone(),
                    equip: false,
                    cycling: false,
                });
            }
            Ability::EquipOr { mana, targets, .. } => {
                return self.ability(&equip_ability(
                    Cost {
                        mana: mana.clone(),
                        ..Default::default()
                    },
                    targets,
                ));
            }
            Ability::Activated {
                cost,
                targets,
                effects,
                cycling,
                ..
            } => AbilityDef::Activated(ActivatedAbility {
                cost: self.cost(cost),
                targets: {
                    let ts = self.targets(targets, effects);
                    // No triggering object: "That creature gains haste"
                    // after a put from the hand is that creature (Meek
                    // Attack).
                    self.tmap.spell = true;
                    ts
                },
                effects: {
                    let es = self.sentences(effects)?;
                    // "Remove any number of charge counters from this
                    // artifact: It deals that much damage to any target."
                    // (Geistflame Reservoir): "that much" is the number
                    // removed, the cost's X.
                    if (cost.remove_x || cost.remove_all)
                        && format!("{es:?}").contains("ThatMuch")
                    {
                        vec![CoreEffect::FixAmount {
                            n: antikythera_core::card::Num::X,
                            then: es,
                        }]
                    } else {
                        es
                    }
                },
                sorcery_speed: cost.sorcery,
                per_turn: cost.per_turn,
                conditions: cost
                    .conditions
                    .iter()
                    .map(|c| self.static_cond(c))
                    .collect(),
                once_ever: cost.once_ever,
                counted: effects.iter().any(counts_activations),
                activators: cost.activators,
                from_hand: *cycling
                    || cost.discard_self
                    || cost.reveal_this
                    || cost.exile_hand
                    // "Put this card from your hand onto the battlefield"
                    // (Urban Retreat): activated from the hand.
                    || effects.iter().flat_map(|s| &s.effects).any(|e| {
                        matches!(e, Effect::PutFromHand { filter, .. } if *filter == Filter::this())
                    }),
                cycling: *cycling,
                from_graveyard: cost.from_graveyard || cost.exile_self,
                from_exile: cost.from_exile,
                keyword: cost.keyword,
                text: render::ability_text(self.card, a, self.lookup),
                reduction: cost.reduce.as_deref().map(|(by, how)| {
                    Box::new(antikythera_core::card::ActivationReduction {
                        by: by.clone(),
                        each: match how {
                            crate::ast::ReduceBy::Each(e) | crate::ast::ReduceBy::Where(e) => {
                                Some(self.count_expr(e))
                            }
                            _ => None,
                        },
                        condition: match how {
                            crate::ast::ReduceBy::If(c) => Some(self.static_cond(c)),
                            _ => None,
                        },
                        target: match how {
                            crate::ast::ReduceBy::Targets(f) => Some(self.filter(f)),
                            _ => None,
                        },
                        per_target: match how {
                            crate::ast::ReduceBy::PerTarget(p) => Some(*p),
                            _ => None,
                        },
                    })
                }),
            }),
            // CR 605.1b: a triggered mana ability, resolving at once.
            Ability::Triggered {
                trigger: Trigger::TappedForMana(o, form),
                condition,
                targets,
                effects,
                ..
            } => {
                let TriggerObj::Filter(f) = o else {
                    return self.err("`is tapped for mana` needs a filter (`enchanted land`)");
                };
                let effects = self.sentences(effects)?;
                if condition.is_some()
                    || !targets.is_empty()
                    || effects.is_empty()
                    || !effects.iter().all(CoreEffect::adds_mana)
                {
                    return self.err("a triggered mana ability only adds mana");
                }
                AbilityDef::ManaTrigger {
                    what: self.filter(f),
                    effects,
                    form: *form,
                }
            }
            // "Whenever a creature is put into a graveyard" means from
            // anywhere, a card from a hand or library too; it compiles to a
            // dies trigger, right only for what can be only on the
            // battlefield ("enchanted artifact"; "Whenever a permanent you
            // control is put into a graveyard", Aetherworks Marvel: only a
            // permanent is a permanent).
            Ability::Triggered {
                trigger:
                    Trigger::PutInGraveyard {
                        obj: TriggerObj::Filter(f) | TriggerObj::ThisOr(f),
                        from_battlefield: false,
                    },
                ..
            } if !f.enchanted
                && (!f.types.is_empty() || !f.any_types.is_empty() || !f.subtypes.is_empty()) =>
            {
                return self.err(
                    "`is put into a graveyard` without `from the battlefield` would mean from anywhere; only `enchanted ...` may omit it",
                );
            }
            // "Do this only once each turn." limits the ability's first
            // "you may" (or "you may cast"): with neither it would limit
            // nothing (a mandatory "put that many +1/+1 counters on each
            // creature you control" happened every time).
            Ability::Triggered {
                limit: antikythera_core::card::TurnLimit::Do,
                effects,
                ..
            } if {
                let dbg = format!("{effects:?}");
                !dbg.contains("YouMay") && !dbg.contains("Cast")
            } =>
            {
                return self.err(
                    "`do once each turn` limits a `you may` (or a cast) in the ability's effects",
                );
            }
            Ability::Triggered {
                trigger,
                condition,
                targets,
                effects,
                from_graveyard,
                from_exile,
                limit,
            } => AbilityDef::Triggered(TriggeredAbility {
                // "for the first time each turn" is "only once each turn".
                limit: if matches!(
                    trigger,
                    Trigger::TargetedFirstTime | Trigger::AttacksWithPower { first: true, .. }
                ) {
                    antikythera_core::card::TurnLimit::Triggers(1)
                } else {
                    *limit
                },
                trigger: self.trigger(trigger),
                condition: match condition {
                    // Meld's intervening "if" (CR 603.4, 701.42a).
                    None if effects
                        .first()
                        .and_then(|s| s.effects.first())
                        .is_some_and(|e| matches!(e, crate::ast::Effect::Meld { .. })) =>
                    {
                        Some(antikythera_core::card::Condition::MeldPair)
                    }
                    None => None,
                    Some(crate::ast::TrigCond::Core(c)) => Some(*c),
                    Some(crate::ast::TrigCond::HadCounter { .. }) => {
                        Some(antikythera_core::card::Condition::TriggerHadCounters)
                    }
                    Some(crate::ast::TrigCond::ItIs(what)) => {
                        let f = match what {
                            crate::ast::ItIs::Filter(f) => self.filter(f),
                            crate::ast::ItIs::Pt(power, toughness) => ObjFilter {
                                power: Some((antikythera_core::card::Cmp::Exactly, *power)),
                                toughness: Some((antikythera_core::card::Cmp::Exactly, *toughness)),
                                ..ObjFilter::default()
                            },
                            crate::ast::ItIs::EnteredThisTurn => {
                                let mut f = ObjFilter::default();
                                f.status.entered_this_turn = true;
                                f
                            }
                            crate::ast::ItIs::HasCounters(kind) => {
                                let mut f = ObjFilter::default();
                                f.status.counter =
                                    Some(antikythera_core::card::CounterQual::Kind(*kind));
                                f
                            }
                        };
                        Some(antikythera_core::card::Condition::Static(
                            self.pool
                                .intern_condition(antikythera_core::card::StaticCondition::TriggerIs(f)),
                        ))
                    }
                    Some(crate::ast::TrigCond::Outstats | crate::ast::TrigCond::OutstatsThat) => {
                        Some(antikythera_core::card::Condition::Evolves)
                    }
                    // From the graveyard and the battlefield both.
                    Some(
                        crate::ast::TrigCond::OrBattlefield
                        | crate::ast::TrigCond::OrBattlefieldOnly(_),
                    ) => {
                        if !*from_graveyard {
                            return self.err(
                                "`if in graveyard or on battlefield` and `only if on battlefield or in graveyard` need `triggered from graveyard`",
                            );
                        }
                        let only = match &condition {
                            Some(crate::ast::TrigCond::OrBattlefieldOnly(c)) => {
                                let c = self.static_cond(c);
                                Some(self.pool.intern_condition(c))
                            }
                            _ => None,
                        };
                        Some(antikythera_core::card::Condition::AlsoOnBattlefield(only))
                    }
                    // Wording: the ability works only from the graveyard.
                    Some(
                        crate::ast::TrigCond::InGraveyard
                        | crate::ast::TrigCond::InGraveyardIf
                        | crate::ast::TrigCond::InGraveyardIfCreature,
                    ) => {
                        if !*from_graveyard {
                            return self.err(
                                "`while in graveyard` and `if in graveyard` need `triggered from graveyard`",
                            );
                        }
                        None
                    }
                    // Wording: the ability works only from exile.
                    Some(crate::ast::TrigCond::InExile) => {
                        if !*from_exile {
                            return self.err("`while exiled` needs `triggered from exile`");
                        }
                        None
                    }
                    Some(crate::ast::TrigCond::ExileIf { suspended, .. }) => {
                        Some(antikythera_core::card::Condition::Static(self.pool.intern_condition(
                            if *suspended {
                                antikythera_core::card::StaticCondition::SourceSuspended
                            } else {
                                antikythera_core::card::StaticCondition::SourceExiled
                            },
                        )))
                    }
                    Some(crate::ast::TrigCond::DefenderMostLife) => {
                        Some(antikythera_core::card::Condition::Static(
                            self.pool.intern_condition(
                                antikythera_core::card::StaticCondition::DefenderMostLife,
                            ),
                        ))
                    }
                    Some(crate::ast::TrigCond::Underpaid) => {
                        let mut f = ObjFilter::default();
                        f.status.underpaid = true;
                        Some(antikythera_core::card::Condition::Static(
                            self.pool
                                .intern_condition(antikythera_core::card::StaticCondition::TriggerIs(f)),
                        ))
                    }
                    Some(crate::ast::TrigCond::ItsStat { stat, cmp, n, .. }) => {
                        let mut f = ObjFilter::default();
                        match stat {
                            crate::ast::ItStat::Power => f.power = Some((*cmp, *n)),
                            crate::ast::ItStat::Toughness => f.toughness = Some((*cmp, *n)),
                            crate::ast::ItStat::ManaValue => {
                                f.mana_value =
                                    Some((*cmp, u8::try_from((*n).max(0)).unwrap_or(u8::MAX)));
                            }
                        }
                        Some(antikythera_core::card::Condition::Static(
                            self.pool
                                .intern_condition(antikythera_core::card::StaticCondition::TriggerIs(f)),
                        ))
                    }
                    Some(crate::ast::TrigCond::Static(c)) => {
                        let c = self.static_cond(c);
                        Some(antikythera_core::card::Condition::Static(
                            self.pool.intern_condition(c),
                        ))
                    }
                    // Two events joined with "or": no wording says which
                    // event a `while` is about.
                    Some(crate::ast::TrigCond::While(_))
                        if matches!(trigger, crate::ast::Trigger::EitherOr(..)) =>
                    {
                        return self.err("`while` after two events joined with `or`");
                    }
                    // "When this enters and whenever this attacks while
                    // saddled": the condition is the second event's.
                    Some(crate::ast::TrigCond::While(c))
                        if matches!(trigger, crate::ast::Trigger::Either(..))
                            || matches!(trigger, crate::ast::Trigger::When(t)
                                if matches!(**t, crate::ast::Trigger::Either(..))) =>
                    {
                        let c = self.static_cond(c);
                        Some(antikythera_core::card::Condition::WhileSecond(
                            self.pool.intern_condition(c),
                        ))
                    }
                    Some(crate::ast::TrigCond::While(c)) => {
                        let c = self.static_cond(c);
                        Some(antikythera_core::card::Condition::While(
                            self.pool.intern_condition(c),
                        ))
                    }
                },
                targets: {
                    let ts = self.targets(targets, effects);
                    let enters_this = |t: &Trigger| matches!(t, Trigger::Enters(TriggerObj::This));
                    self.tmap.they_target = !ts.is_empty()
                        && (enters_this(trigger)
                            || matches!(trigger, Trigger::When(t) if enters_this(t)));
                    ts
                },
                effects: self.sentences(effects)?,
                from_graveyard: *from_graveyard,
                from_exile: *from_exile,
            }),
            // "If an opponent would lose life during your turn, ...".
            Ability::Replacement(r)
                if matches!(
                    r.event,
                    crate::ast::Replaces::LoseLife {
                        your_turn: true,
                        ..
                    }
                ) =>
            {
                let a = AbilityDef::Replacement(self.replacement(r)?);
                return self.while_holds(a, StaticCondition::YourTurn, "during your turn");
            }
            // "If damage would be dealt to this creature while it has a
            // +1/+1 counter on it, ..." (Ugin's Conjurant).
            Ability::Replacement(r) if r.cond.is_some() => {
                let a = AbilityDef::Replacement(self.replacement(r)?);
                let c = self.static_cond(r.cond.as_ref().expect("checked"));
                return self.while_holds(a, c, "a replacement's \"while\"");
            }
            // "Polukranos enters with six +1/+1 counters on it. It escapes
            // with twelve +1/+1 counters on it instead.": the enters-with
            // counters only if it didn't escape.
            Ability::Replacement(Replacement {
                event: Replaces::Enters,
                outcome:
                    antikythera_core::card::Replacement::EnterWithCounters {
                        kind,
                        n: Num::N(n),
                    },
                ..
            }) if self.card.abilities.iter().any(|a| {
                matches!(a, Ability::Mechanic(Mechanic::EscapesWithInstead(_)))
            }) =>
            {
                let cond = self.pool.intern_condition(StaticCondition::Not(Box::new(
                    StaticCondition::Escaped,
                )));
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithCountersIf {
                        cond,
                        kind: *kind,
                        n: *n,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                })
            }
            Ability::Replacement(r) => AbilityDef::Replacement(self.replacement(r)?),
            // CR 701.43: modeled as an attack trigger: exerting is "it
            // doesn't untap during your next untap step".
            // CR 702.24a: "At the beginning of your upkeep, put an age
            // counter on this permanent, then sacrifice it unless you pay
            // its upkeep cost for each age counter on it."
            Ability::CumulativeUpkeepDo(effects) => {
                return self.ability(&Ability::Triggered {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: Trigger::BeginningOfStep {
                        step: antikythera_core::turn::Step::Upkeep,
                        whose: Who::You,
                    },
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![Sentence::new(vec![
                        crate::ast::Effect::CumulativeUpkeepDo(effects.clone()),
                    ])],
                });
            }
            Ability::Exert(effects) => {
                let exert = Sentence::new(vec![crate::ast::Effect::SkipNextUntap {
                    to: Recipient::Source,
                    steps: false,
                }]);
                // With targets: "you may exert it; when you do, ..." (the
                // reflexive trigger's targets are chosen once it's exerted,
                // CR 603.12).
                if !crate::ast::exert_parts(effects).0.is_empty() {
                    return exert_marked(self.ability(&Ability::Triggered {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: Trigger::Attacks(TriggerObj::This),
                        condition: None,
                        targets: Vec::new(),
                        effects: vec![
                            Sentence::new(vec![crate::ast::Effect::YouMay(vec![exert])]),
                            effects[0].clone(),
                        ],
                    }));
                }
                let mut inner = vec![exert];
                inner.extend(effects.iter().cloned());
                return exert_marked(self.ability(&Ability::Triggered {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: Trigger::Attacks(TriggerObj::This),
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![Sentence::new(vec![crate::ast::Effect::YouMay(inner)])],
                }));
            }
            Ability::Static {
                filter,
                mods,
                condition,
                ..
            } => {
                // "Each creature with the greatest mana value has ..."
                // (Favor of the Mighty): the layers would judge the
                // comparison by the characteristics they are computing
                // (unbounded recursion), so the form is refused.
                if filter.status.greatest.is_some() {
                    return self.err(
                        "a static ability's subject can't compare with `with greatest`".to_string(),
                    );
                }
                // "As long as equipped creature is attacking, it has first
                // strike ..." (The Masamune): the attacking equipped
                // creature is what's affected, which the layers judge.
                let attacking_host = filter.enchanted
                    && matches!(condition, Some(crate::ast::StaticCond::AttachedIs(f))
                        if *f == (Filter { attacking: true, ..Filter::default() }));
                let moved;
                let (filter, condition) = if attacking_host {
                    moved = Filter {
                        attacking: true,
                        ..filter.clone()
                    };
                    (&moved, &None)
                } else {
                    (filter, condition)
                };
                // "Creatures blocking or blocked by this creature have
                // lifelink." (Alms Beast): the layers don't judge a combat
                // relation, so the ability would reach every creature.
                if filter.combat_with.is_some() {
                    return self.err(
                        "a static ability's subject can't name a combat relation: the layers would ignore it",
                    );
                }
                let condition = condition.as_ref().map(|c| self.static_cond(c));
                if let Some(why) = condition.as_ref().and_then(layers_ignore) {
                    return self.err(format!(
                        "a static ability's condition {why}: the layers would ignore it (it would hold whatever that state)"
                    ));
                }
                AbilityDef::Static(StaticAbility {
                    affected: self.filter(filter),
                    parts: {
                        let mut parts = Vec::new();
                        let granting = std::mem::replace(&mut self.granting, filter.enchanted);
                        for m in mods {
                            // "is a Mountain, Forest, and Plains": the first
                            // replaces its land types, the rest add to it.
                            if *m == Mod::AddAllLandTypes {
                                parts.extend(
                                    Color::ALL.iter().map(|c| Modification::AddLandType(*c)),
                                );
                                continue;
                            }
                            if let Mod::SetLandTypes(lands) = m {
                                for (i, c) in lands.iter().enumerate() {
                                    parts.push(if i == 0 {
                                        Modification::SetLandType(*c)
                                    } else {
                                        Modification::AddLandType(*c)
                                    });
                                }
                                continue;
                            }
                            // "has defender, and loses all other abilities": the
                            // loss applies before what it gains in layer 6 (CR
                            // 613.1f: the effect's parts in order).
                            if *m == Mod::RemoveAllAbilities {
                                parts.insert(0, Modification::RemoveAllAbilities);
                                continue;
                            }
                            // "Creatures you control have \"{T}: Add {R}, {G},
                            // or {W}.\"": one mana ability per choice, as on a
                            // card (`split_mana`).
                            if let Mod::AddAbility(a) = m
                                && let Ability::Mana(ms) = &**a
                                && ms.len() > 1
                            {
                                for one in ms {
                                    let one = Mod::AddAbility(Box::new(Ability::Mana(vec![*one])));
                                    parts.push(self.modification_or_grant(&one)?);
                                }
                                continue;
                            }
                            parts.push(self.modification_or_grant(m)?);
                        }
                        self.granting = granting;
                        parts
                    },
                    condition,
                })
            }
            Ability::EntersUnderOpponent => AbilityDef::Replacement(ReplacementAbility {
                replaces: antikythera_core::card::Replaces::Enters,
                replacement: antikythera_core::card::Replacement::EnterUnderOpponent,
                then: Vec::new(),
                condition: None,
                joined: false,
                may: false,
            }),
            // "As this creature enters, mill four cards." (CR 614.1c).
            Ability::AsEntersDo { cond, effects } => {
                let condition = cond.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                let then = self.sentences(effects)?;
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterDoing,
                    then,
                    condition,
                    joined: false,
                    may: false,
                })
            }
            Ability::EntersWithIf { n, kind, cond, .. } => {
                let c = self.static_cond(cond);
                let cond = self.pool.intern_condition(c);
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithCountersIf {
                        cond,
                        kind: *kind,
                        n: *n,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                })
            }
            // "enters tapped if it's not your turn" is "unless it's your
            // turn" (CR 614.1d).
            Ability::EntersTappedIfNotYourTurn => {
                let c = self.static_cond(&StaticCond::YourTurn);
                let i = self.pool.intern_condition(c);
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterTappedUnless(i),
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                })
            }
            Ability::EntersTappedUnlessReveal { filter, or, behold } => {
                let f = self.filter(filter);
                let filter = self.pool.intern_filter(f);
                let or = or.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterTappedUnlessReveal {
                        filter,
                        or,
                        behold: *behold,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                })
            }
            // "If X is 2 or less, it enters tapped": unless it isn't.
            Ability::EntersTappedIf(c) => {
                let c = StaticCondition::Not(Box::new(self.static_cond(c)));
                let i = self.pool.intern_condition(c);
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterTappedUnless(i),
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                })
            }
            Ability::EntersTappedUnless(c) => {
                let c = self.static_cond(c);
                let i = self.pool.intern_condition(c);
                AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterTappedUnless(i),
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                })
            }
            Ability::AttackUnless {
                cond,
                attack,
                block,
                negated,
            } => {
                let c = self.static_cond(cond);
                AbilityDef::AttackUnless {
                    condition: self.pool.intern_condition(c),
                    attack: *attack,
                    block: *block,
                    negated: *negated,
                }
            }
            // CR 702.179e: "Max speed — [ability]" means "As long as you
            // have max speed, this object has [ability]": the ability's
            // own condition.
            Ability::Labeled { label, ability } if label == "Max speed" => {
                let a = self.ability(ability)?;
                return self.while_holds(a, StaticCondition::MaxSpeed, "max speed");
            }
            // CR 721.2a: "As long as this permanent has N or more charge
            // counters on it, it has [ability]."
            Ability::StationAbility { n, ability } => {
                let a = self.ability(ability)?;
                let c = self.static_cond(&StaticCond::SourceCounters {
                    kind: antikythera_core::card::CounterKind::Charge,
                    n: *n,
                    at_least: true,
                });
                return self.while_holds(a, c, "a station level");
            }
            // "• Khans — ...": the ability while that option was chosen as
            // the permanent entered (CR 614.12).
            Ability::Labeled { label, ability } if let Some(i) = named_option(self.card, label) => {
                let a = self.ability(ability)?;
                return self.while_holds(a, StaticCondition::Chose(i), "a named option");
            }
            // CR 702.57a: "Forecast — [Activated ability]" means "[Activated
            // ability]. Activate only during your upkeep and only once each
            // turn." (from the hand, revealing the card).
            Ability::Labeled { label, ability } if label == "Forecast" => {
                let mut a = self.ability(ability)?;
                let AbilityDef::Activated(aa) = &mut a else {
                    return self.err("forecast labels an activated ability");
                };
                if !aa.from_hand {
                    return self.err("a forecast ability reveals the card from the hand");
                }
                aa.conditions.push(StaticCondition::During(
                    antikythera_core::card::TurnTime::YourUpkeep,
                ));
                aa.per_turn = 1;
                return Ok(a);
            }
            Ability::Labeled { ability, .. } => return self.ability(ability),
            // "During your turn, prevent all damage that would be dealt to
            // this creature."
            Ability::DuringYourTurn(ability) => {
                let a = self.ability(ability)?;
                return self.while_holds(a, StaticCondition::YourTurn, "during your turn");
            }
            Ability::BlockRule(r) => AbilityDef::BlockRule(match r {
                crate::ast::BlockRule::NotBy(f) => antikythera_core::card::BlockRule::NotBy(self.filter(f)),
                crate::ast::BlockRule::OnlyBy(f) => {
                    antikythera_core::card::BlockRule::OnlyBy(self.filter(f))
                }
                crate::ast::BlockRule::AtMostOne => antikythera_core::card::BlockRule::AtMostOne,
                crate::ast::BlockRule::NotByGreaterPower
                | crate::ast::BlockRule::NotByGreaterPowerWorded => {
                    antikythera_core::card::BlockRule::NotByGreaterPower
                }
                crate::ast::BlockRule::NotByLesserPower => {
                    antikythera_core::card::BlockRule::NotByLesserPower
                }
                crate::ast::BlockRule::BlocksOnly(f) => {
                    antikythera_core::card::BlockRule::BlocksOnly(self.filter(f))
                }
                crate::ast::BlockRule::NotByWorded(f) => {
                    antikythera_core::card::BlockRule::NotBy(self.filter(f))
                }
                crate::ast::BlockRule::CantBlock(f) => {
                    antikythera_core::card::BlockRule::CantBlock(self.filter(f))
                }
                crate::ast::BlockRule::MinBlockers(n) => antikythera_core::card::BlockRule::MinBlockers(*n),
                crate::ast::BlockRule::BlocksShadow { had } => {
                    antikythera_core::card::BlockRule::BlocksShadow { had: *had }
                }
                crate::ast::BlockRule::BlocksLandwalk => antikythera_core::card::BlockRule::BlocksLandwalk,
                crate::ast::BlockRule::BlocksAdditional(n) => {
                    antikythera_core::card::BlockRule::BlocksAdditional(*n)
                }
                crate::ast::BlockRule::BlocksAsReach(f) => {
                    antikythera_core::card::BlockRule::BlocksAsReach(self.filter(f))
                }
            }),
            Ability::EntersAsCopy(f, way) => AbilityDef::EntersAsCopy(self.filter(f), *way),
            Ability::EntersAsCopyIf(f, way, cond) => {
                let c = self.static_cond(cond);
                let cond = Some(self.pool.intern_condition(c));
                AbilityDef::EntersAsCopy(self.filter(f), antikythera_core::card::EntersCopy { cond, ..*way })
            }
            Ability::AsEntersChoose { kind, .. } => {
                AbilityDef::AsEntersChoose(self.choice_kind(kind))
            }
            Ability::CostChange {
                filter,
                whose,
                generic,
                cond,
                per,
                first,
                flash,
                from,
                floor,
                off_turn,
                less_colors,
                colored_only,
                per_caster,
                and_abilities: _,
                target,
            } => {
                // "The first kicked spell you cast each turn costs {1}
                // less" (Vine Gecko): whether the spell is kicked isn't
                // known to the cost change (`cost_change_applies` checks
                // no cast state), so it would apply to every spell.
                if filter.status.kicked {
                    return self.err("a cost change can't name kicked spells");
                }
                let cond = cond.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                AbilityDef::CostChange(antikythera_core::card::CostChange {
                    spells: self.filter(filter),
                    whose: *whose,
                    generic: *generic,
                    cond,
                    // "... and can be cast as though it had flash" (CR
                    // 702.8).
                    grant: flash.then(|| {
                        Box::new(antikythera_core::card::SpellGrant {
                            keywords: KeywordSet::of([Keyword::Flash]),
                            storm: false,
                            affinity: None,
                            uncounterable: false,
                            spend: antikythera_core::card::SpendAs::Normal,
                            spend_abilities: false,
                            abilities_only: false,
                            conspire: false,
                            casualty: 0,
                            ripple: 0,
                            replicate: false,
                            alt: None,
                            alt_once: false,
                        })
                    }),
                    per: *per,
                    first: *first,
                    from: *from,
                    floor: *floor,
                    off_turn: *off_turn,
                    less_colors: *less_colors,
                    less_colored_only: *colored_only,
                    target: target.as_ref().map(|t| {
                        Box::new(antikythera_core::card::CostTarget {
                            this: t.this,
                            you: t.you,
                            filter: t.filter.as_ref().map(|f| self.filter(f)),
                            each: t.each,
                        })
                    }),
                    pay_life: ColorSet::default(),
                    pay_life_all: false,
                    per_caster: *per_caster,
                })
            }
            Ability::SpellsHave {
                filter,
                from,
                whose,
                keywords,
                storm,
                affinity,
                uncounterable,
                spend,
                control: _,
                conspire,
                casualty,
                ripple,
                replicate,
                first,
                ..
            } => AbilityDef::CostChange(antikythera_core::card::CostChange {
                spells: self.filter(filter),
                whose: *whose,
                generic: 0,
                cond: None,
                grant: Some(Box::new(antikythera_core::card::SpellGrant {
                    keywords: KeywordSet::of(keywords.iter().copied()),
                    storm: *storm,
                    affinity: affinity.as_ref().map(|f| self.filter(f)),
                    uncounterable: *uncounterable,
                    spend: spend.map_or(antikythera_core::card::SpendAs::Normal, |s| s.0),
                    spend_abilities: spend.is_some_and(|s| s.2),
                    abilities_only: spend.is_some_and(|s| s.3),
                    conspire: *conspire,
                    casualty: *casualty,
                    ripple: *ripple,
                    replicate: *replicate,
                    alt: None,
                    alt_once: false,
                })),
                per: None,
                first: *first,
                from: *from,
                floor: 0,
                off_turn: false,
                less_colors: ColorSet::default(),
                less_colored_only: false,
                target: None,
                pay_life: ColorSet::default(),
                pay_life_all: false,
                per_caster: false,
            }),
            Ability::PayLifeFor { filter, color, all } => {
                AbilityDef::CostChange(antikythera_core::card::CostChange {
                    spells: self.filter(filter),
                    whose: Who::You,
                    generic: 0,
                    cond: None,
                    grant: None,
                    per: None,
                    first: false,
                    from: antikythera_core::card::SpellFrom::Anywhere,
                    floor: 0,
                    off_turn: false,
                    less_colors: ColorSet::default(),
                less_colored_only: false,
                    target: None,
                    pay_life: ColorSet::of([*color]),
                    pay_life_all: *all,
                    per_caster: false,
                })
            }
            Ability::SpellsAlt {
                filter,
                from,
                cost,
                once,
            } => AbilityDef::CostChange(antikythera_core::card::CostChange {
                spells: self.filter(filter),
                whose: Who::You,
                generic: 0,
                cond: None,
                grant: Some(Box::new(antikythera_core::card::SpellGrant {
                    alt: Some(Box::new(self.cost(cost))),
                    alt_once: *once,
                    ..Default::default()
                })),
                per: None,
                first: false,
                from: *from,
                floor: 0,
                off_turn: false,
                less_colors: ColorSet::default(),
                less_colored_only: false,
                target: None,
                pay_life: ColorSet::default(),
                pay_life_all: false,
                per_caster: false,
            }),
            Ability::Protection(f) => {
                let f = self.filter(f);
                // "protection from creatures of the chosen type" (Riders of
                // Gavony): the protection is judged without the source that
                // chose, so it would protect from nothing.
                if f.chosen || f.or.as_deref().is_some_and(|o| o.chosen) {
                    return self
                        .err("protection from a chosen type or color of a filter isn't supported");
                }
                // "protection from mana value 3 or greater" (Mistmeadow
                // Skulk): protection is judged on characteristics alone
                // (`Characteristics::protected_from`), which hold no mana
                // value, so it would protect from everything.
                // A mana value alone is judged by the source's printed mana
                // value (`Characteristics::protected_from`).
                let mut side = Some(&f);
                let mut state = false;
                let mut first = true;
                while let Some(s) = side {
                    let mv_only = std::mem::take(&mut first)
                        && s.or.is_none()
                        && !antikythera_core::card::ObjFilter {
                            mana_value: None,
                            ..s.clone()
                        }
                        .needs_state_own();
                    state |= s.needs_state_own() && !mv_only;
                    side = s.or.as_deref();
                }
                if state {
                    return self.err(
                        "protection from a mana value or a game-state quality isn't supported",
                    );
                }
                AbilityDef::Protection(f)
            }
            Ability::Landwalk(f) => AbilityDef::Landwalk(self.filter(f)),
            Ability::HexproofFrom(f) => AbilityDef::HexproofFrom(self.filter(f)),
            Ability::Untargetable {
                from,
                spells,
                abilities,
                opponents,
            } => AbilityDef::Untargetable(Box::new(antikythera_core::card::Untargetable {
                from: self.filter(from),
                spells: *spells,
                abilities: *abilities,
                opponents: *opponents,
            })),
            Ability::OpeningHand => AbilityDef::OpeningHand,
            Ability::PlotLess(n) => AbilityDef::PlotLess(*n),
            Ability::DashLess(n) => AbilityDef::DashLess(*n),
            Ability::TargetedLife(n) => AbilityDef::TargetedLife(*n),
            Ability::AttachOnly(f) => AbilityDef::AttachOnly(self.filter(f)),
            // The delayed trigger the revealed card leaves (CR 603.7).
            Ability::OpeningHandReveal {
                step,
                whose,
                effects,
                ..
            } => {
                let def = self.ability(&Ability::Triggered {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: Trigger::BeginningOfStep {
                        step: *step,
                        whose: *whose,
                    },
                    condition: None,
                    targets: Vec::new(),
                    effects: effects.clone(),
                })?;
                AbilityDef::OpeningHandReveal(self.pool.register_ability(def))
            }
            Ability::TriggerAgain {
                filter,
                entering,
                battlefield,
                cause,
                suppress,
                condition,
                emblems,
            } => {
                let condition = condition.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                AbilityDef::TriggerAgain {
                    filter: self.filter(filter),
                    entering: entering.as_ref().map(|f| self.filter(f)),
                    battlefield: *battlefield,
                    cause: *cause,
                    suppress: *suppress,
                    condition,
                    emblems: *emblems,
                }
            }
            Ability::Unpreventable { from, combat } => {
                let from = from.as_ref().map(|f| {
                    let f = self.filter(f);
                    self.pool.intern_filter(f)
                });
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::Unpreventable {
                        from,
                        combat: *combat,
                    },
                    condition: None,
                }
            }
            Ability::UntapLimit { players, n, filter } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::UntapLimit {
                        players: *players,
                        n: *n,
                        filter: self.pool.intern_filter(f),
                    },
                    condition: None,
                }
            }
            Ability::ActivateRule {
                class,
                of,
                twice,
                your_turn,
                wording,
                cond,
            } => {
                let of = of.as_ref().map(|f| {
                    let f = self.filter(f);
                    self.pool.intern_filter(f)
                });
                let condition = cond.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::ActivateRule {
                        class: *class,
                        of,
                        twice: *twice,
                        your_turn: *your_turn,
                        wording: *wording,
                    },
                    condition,
                }
            }
            Ability::NoLegendRuleFor { filter } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::NoLegendRuleFor {
                        filter: self.pool.intern_filter(f),
                    },
                    condition: None,
                }
            }
            Ability::CantAttackYou {
                filter,
                planeswalkers,
                block_yours,
                block_only,
            } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::CantAttackYou {
                        attackers: self.pool.intern_filter(f),
                        planeswalkers: *planeswalkers,
                        block_yours: *block_yours,
                        block_only: *block_only,
                    },
                    condition: None,
                }
            }
            Ability::CantEnterFrom { filter, zones } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::CantEnterFrom {
                        cards: self.pool.intern_filter(f),
                        zones: *zones,
                    },
                    condition: None,
                }
            }
            Ability::CantCastFrom { filter, zones } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::CantCastFrom {
                        spells: self.pool.intern_filter(f),
                        zones: *zones,
                    },
                    condition: None,
                }
            }
            Ability::CastLimitOf {
                players, filter, ..
            } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::CastLimitOf {
                        players: *players,
                        spells: self.pool.intern_filter(f),
                    },
                    condition: None,
                }
            }
            Ability::CantCastBy { players, filter } => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::CantCastBy {
                        players: *players,
                        spells: self.pool.intern_filter(f),
                    },
                    condition: None,
                }
            }
            Ability::CantBeCast(filter) => {
                let f = self.filter(filter);
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::CantCast {
                        spells: self.pool.intern_filter(f),
                    },
                    condition: None,
                }
            }
            Ability::ActivationCost {
                sources,
                by,
                more,
                min_one,
                class,
                activator,
                per,
                pay: _,
            } => {
                let sources = match sources {
                    crate::ast::ActivationSources::Filter(filter) => {
                        let f = self.filter(filter);
                        antikythera_core::card::AbilitySources::Filter(self.pool.intern_filter(f))
                    }
                    crate::ast::ActivationSources::Any => antikythera_core::card::AbilitySources::Any,
                    crate::ast::ActivationSources::ChosenName => {
                        antikythera_core::card::AbilitySources::ChosenName
                    }
                };
                AbilityDef::PlayerStatic {
                    kind: antikythera_core::card::PlayerStaticKind::ActivationCost {
                        sources,
                        by: *by,
                        more: *more,
                        min_one: *min_one,
                        class: *class,
                        activator: *activator,
                        per: *per,
                    },
                    condition: None,
                }
            }
            Ability::PlayerStatic { kind, cond } => {
                let condition = match cond {
                    Some(c) => {
                        let c = self.static_cond(c);
                        Some(self.pool.intern_condition(c))
                    }
                    None => None,
                };
                AbilityDef::PlayerStatic {
                    kind: *kind,
                    condition,
                }
            }
            Ability::Mechanic(m) => match m {
                Mechanic::Toxic(n) => AbilityDef::Toxic(*n),
                Mechanic::CounterChoiceTwo(kinds) => AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithTwoCountersOf {
                        kinds: *kinds,
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                }),
                Mechanic::CounterChoice(kinds, escapes) => {
                    let cond =
                        escapes.then(|| self.pool.intern_condition(StaticCondition::Escaped));
                    AbilityDef::Replacement(ReplacementAbility {
                        replaces: antikythera_core::card::Replaces::Enters,
                        replacement: antikythera_core::card::Replacement::EnterWithCounterChoice {
                            kinds: *kinds,
                            cond,
                        },
                        then: Vec::new(),
                        condition: None,
                        joined: false,
                        may: false,
                    })
                }
                Mechanic::Bloodthirst(n)
                | Mechanic::EscapesWith(n)
                | Mechanic::EscapesWithInstead(n)
                | Mechanic::KickedWith(n, ..) => {
                    let cond = self.pool.intern_condition(match m {
                        Mechanic::EscapesWith(_) | Mechanic::EscapesWithInstead(_) => {
                            StaticCondition::Escaped
                        }
                        Mechanic::KickedWith(..) => StaticCondition::Kicked,
                        _ => StaticCondition::happened(TurnEvent::Damaged, TurnWho::Opponent),
                    });
                    AbilityDef::Replacement(ReplacementAbility {
                        replaces: antikythera_core::card::Replaces::Enters,
                        replacement: antikythera_core::card::Replacement::EnterWithCountersIf {
                            cond,
                            kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                            n: *n,
                        },
                        then: Vec::new(),
                        condition: None,
                        joined: false,
                        may: false,
                    })
                }
                Mechanic::Buyback(_)
                | Mechanic::BuybackCost(_)
                | Mechanic::KeywordCost(
                    crate::ast::CostKeyword::Evoke
                    | crate::ast::CostKeyword::Entwine
                    | crate::ast::CostKeyword::Escalate
                    | crate::ast::CostKeyword::Freerunning
                    | crate::ast::CostKeyword::Replicate,
                    _,
                )
                | Mechanic::MorphCost(_)
                | Mechanic::Evoke(_)
                | Mechanic::Madness(_)
                | Mechanic::Mayhem(_)
                | Mechanic::Foretell(_)
                | Mechanic::Plot(_)
                | Mechanic::Sneak(_)
                | Mechanic::Harmonize(_)
                | Mechanic::WebSlinging(_)
                | Mechanic::Suspend(..)
                | Mechanic::Entwine(_)
                | Mechanic::Escape(..)
                | Mechanic::Morph(_)
                | Mechanic::Megamorph(_)
                | Mechanic::Disguise(_)
                | Mechanic::DisguiseLess(..)
                | Mechanic::Dash(_)
                | Mechanic::Warp(_)
                | Mechanic::WarpLife(..)
                | Mechanic::WarpGraveyard
                | Mechanic::BlitzGraveyard
                | Mechanic::Bestow(_)
                | Mechanic::Mutate(_)
                | Mechanic::MutateGraveyard
                | Mechanic::Overload(_)
                | Mechanic::Splice(_)
                | Mechanic::SpliceCost(_)
        | Mechanic::SpliceInstantSorcery(_)
                | Mechanic::Bargain
                | Mechanic::Conspire
                | Mechanic::Compleated
                | Mechanic::Casualty(_)
                | Mechanic::Dredge(_)
                | Mechanic::Storm
                | Mechanic::Gravestorm
                | Mechanic::Awaken(..)
                | Mechanic::Assist
                | Mechanic::Myriad
                | Mechanic::Prototype(..)
                | Mechanic::Blitz(_)
                | Mechanic::Escalate(_)
                | Mechanic::Prowl(_)
                | Mechanic::Miracle(_)
                | Mechanic::Emerge(_)
                            | Mechanic::Offering(_)
                | Mechanic::Replicate(_)
                | Mechanic::Multikicker(_)
                | Mechanic::Disturb(_)
                | Mechanic::GraveyardExile
                | Mechanic::Teamwork(_)
                | Mechanic::Ripple(_)
                | Mechanic::Strive(_)
                | Mechanic::StriveUnlabeled(_)
                | Mechanic::Ascend
                | Mechanic::Storied
                | Mechanic::StartYourEngines
                | Mechanic::BecomesDay
                | Mechanic::Daybound
                | Mechanic::Nightbound => {
                    return self.err("a cost of the card, not an ability");
                }
                // CR 702.175a: "When this permanent enters, if its
                // offspring cost was paid, create a token that's a copy of
                // it, except it's 1/1."
                Mechanic::Offspring(_) => {
                    let Some(token) = self.token else {
                        return self.err("the token is missing");
                    };
                    let cond = self.pool.intern_condition(StaticCondition::OffspringPaid);
                    AbilityDef::Triggered(TriggeredAbility {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: TriggerSpec::Enters(CoreTriggerObj::This),
                        condition: Some(antikythera_core::card::Condition::Static(cond)),
                        targets: Vec::new(),
                        effects: vec![CoreEffect::CreateToken {
                            token,
                            count: Num::N(1),
                            who: CoreRecipient::You,
                            tapped: false,
                            attached: None,
                        }],
                    })
                }
                Mechanic::Ninjutsu(cost) => self.keyword_ability(
                    a,
                    CoreCost {
                        mana: cost.clone(),
                        ..CoreCost::default()
                    },
                    Vec::new(),
                    vec![CoreEffect::EnterAttacking],
                    Some(antikythera_core::card::ActivatedKeyword::Ninjutsu),
                ),
                // CR 702.97a: "[Cost], Exile this card from your graveyard:
                // Put a number of +1/+1 counters equal to the power of the
                // card you exiled on target creature. Activate only as a
                // sorcery."
                Mechanic::Scavenge(cost) => {
                    let Some(i) = self.scavenge else {
                        return self.err("scavenge's count is missing");
                    };
                    self.keyword_ability(
                        a,
                        CoreCost {
                            mana: cost.clone(),
                            exile_self: true,
                            ..CoreCost::default()
                        },
                        vec![TargetSpec::Creature],
                        vec![CoreEffect::AddCounters {
                            kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                            count: Num::Count(i),
                            to: CoreRecipient::Target(0),
                        }],
                        None,
                    )
                }
                Mechanic::Backup(n) => self.backup(a, *n)?,
                // CR 702.123a: "When this permanent enters, you may put N
                // +1/+1 counters on it. If you don't, create N 1/1
                // colorless Servo artifact creature tokens."
                Mechanic::Fabricate(n) => {
                    let Some(token) = self.pool.lookup(SERVO) else {
                        return self.err(format!("unknown token \"{SERVO}\""));
                    };
                    AbilityDef::Triggered(TriggeredAbility {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: TriggerSpec::Enters(CoreTriggerObj::This),
                        condition: None,
                        targets: Vec::new(),
                        effects: vec![CoreEffect::Fabricate { count: *n, token }],
                    })
                }
                // CR 702.75a: "When this permanent enters, look at the top
                // N cards of your library. Exile one of them face down and
                // put the rest on the bottom of your library in a random
                // order."
                Mechanic::Hideaway(n) => AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::Enters(CoreTriggerObj::This),
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![CoreEffect::Hideaway { count: *n }],
                }),
                // CR 702.112a: "When this creature deals combat damage to a
                // player, if it isn't renowned, put N +1/+1 counters on it
                // and it becomes renowned."
                Mechanic::Renown(n) => AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::DealsCombatDamageToPlayer(CoreTriggerObj::This),
                    condition: Some(antikythera_core::card::Condition::NotRenowned),
                    targets: Vec::new(),
                    effects: vec![
                        CoreEffect::AddCounters {
                            kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                            count: Num::N(*n),
                            to: CoreRecipient::Source,
                        },
                        CoreEffect::BecomeRenowned,
                    ],
                }),
                // CR 702.98a: the first of unleash's two static abilities
                // (the card adds the second, `unleash_static`).
                // CR 702.136a: riot, "You may have this permanent enter
                // with an additional +1/+1 counter on it. If you don't, it
                // gains haste."
                // CR 702.82a, 702.38a, 702.104a: devour, amplify, tribute.
                Mechanic::Devour(..)
                | Mechanic::Amplify(_)
                | Mechanic::Tribute(_)
                | Mechanic::ExileEnters(..) => {
                    AbilityDef::Replacement(ReplacementAbility {
                        replaces: antikythera_core::card::Replaces::Enters,
                        replacement: match m {
                            Mechanic::Devour(k, n) => antikythera_core::card::Replacement::EnterDevour {
                                kind: k.unwrap_or(antikythera_core::card::CardType::Creature),
                                n: *n,
                            },
                            Mechanic::Amplify(n) => antikythera_core::card::Replacement::EnterAmplify(*n),
                            Mechanic::ExileEnters(k, n) => {
                                antikythera_core::card::Replacement::EnterExileGraveyard { kind: *k, n: *n }
                            }
                            Mechanic::Tribute(n) => antikythera_core::card::Replacement::EnterTribute(*n),
                            _ => unreachable!("matched above"),
                        },
                        then: Vec::new(),
                        condition: None,
                        joined: false,
                        may: false,
                    })
                }
                Mechanic::Unleash | Mechanic::Riot => AbilityDef::Replacement(ReplacementAbility {
                    replaces: antikythera_core::card::Replaces::Enters,
                    replacement: antikythera_core::card::Replacement::EnterWithCountersMay {
                        kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                        n: 1,
                        haste: matches!(m, Mechanic::Riot),
                    },
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                }),
                // CR 702.184a: "Tap another untapped creature you control:
                // Put a number of charge counters on this permanent equal
                // to the tapped creature's power. Activate only as a
                // sorcery."
                // CR 702.44a: "If this object is entering as a creature,
                // ignoring any type-changing effects that would affect it,
                // it enters with a +1/+1 counter on it for each color of
                // mana spent to cast it. Otherwise, it enters with a charge
                // counter on it for each color of mana spent to cast it."
                // The printed card decides which (CR 702.44a's "ignoring
                // type-changing effects"); a permanent not cast spent no
                // mana (CR 702.44b).
                // CR 702.53a: "[Cost], Discard this card: Search your
                // library for a card with the same mana value as the
                // discarded card, reveal that card, and put it into your
                // hand. Then shuffle your library. Activate only as a
                // sorcery." The discarded card's mana value is the
                // printed card's.
                Mechanic::Transmute(cost) => {
                    let mv = u8::try_from(self.card.cost.mana_value()).unwrap_or(u8::MAX);
                    let ability = Ability::Activated {
                        cost: Cost {
                            mana: cost.clone(),
                            discard_self: true,
                            sorcery: true,
                            restrict: vec![crate::ast::Restrict::Sorcery],
                            ..Cost::default()
                        },
                        targets: Vec::new(),
                        effects: vec![Sentence::new(vec![Effect::Search {
                            filter: Filter {
                                mana_value: Some((antikythera_core::card::Cmp::Exactly, mv)),
                                ..Filter::default()
                            },
                            count: Num::N(1),
                            up_to: false,
                            to: antikythera_core::card::SearchTo::Hand,
                            reveal: true,
                            that_card: false,
                            or_card: crate::ast::OrCard::No,
                            graveyard: false,
                            name: None,
                            who: None,
                            may: false,
                            old: false,
                            those: false,
                            more: None,
                        }])],
                        equip: false,
                        cycling: false,
                    };
                    return self.ability(&ability);
                }
                // The count pushed for it (`CardCompiler::sunburst`): the
                // damage dealt to your opponents this turn.
                Mechanic::BloodthirstX => {
                    let Some(i) = self.sunburst else {
                        return self.err("bloodthirst's count is missing");
                    };
                    AbilityDef::Replacement(ReplacementAbility {
                        replaces: antikythera_core::card::Replaces::Enters,
                        replacement: antikythera_core::card::Replacement::EnterWithCounters {
                            kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                            n: Num::Count(i),
                        },
                        then: Vec::new(),
                        condition: None,
                        joined: false,
                        may: false,
                    })
                }
                Mechanic::Sunburst | Mechanic::ModularSunburst => {
                    let Some(i) = self.sunburst else {
                        return self.err("sunburst's count is missing");
                    };
                    let kind = if self
                        .card
                        .types
                        .contains(&antikythera_core::card::CardType::Creature)
                    {
                        antikythera_core::card::CounterKind::PlusOnePlusOne
                    } else {
                        antikythera_core::card::CounterKind::Charge
                    };
                    AbilityDef::Replacement(ReplacementAbility {
                        replaces: antikythera_core::card::Replaces::Enters,
                        replacement: antikythera_core::card::Replacement::EnterWithCounters {
                            kind,
                            n: Num::Count(i),
                        },
                        then: Vec::new(),
                        condition: None,
                        joined: false,
                        may: false,
                    })
                }
                Mechanic::Station => {
                    let Some(i) = self.station else {
                        return self.err("station's count is missing");
                    };
                    let mut f = antikythera_core::card::ObjFilter::creatures()
                        .who(antikythera_core::card::Who::You)
                        .other();
                    f.tapped = Some(false);
                    AbilityDef::Activated(ActivatedAbility {
                        counted: false,
                        cost: CoreCost {
                            sacrifice: Some(CoreSacCost::Filter(f)),
                            chosen: antikythera_core::card::ChosenCost::Tap,
                            ..CoreCost::default()
                        },
                        targets: Vec::new(),
                        effects: vec![CoreEffect::AddCounters {
                            kind: antikythera_core::card::CounterKind::Charge,
                            count: Num::Count(i),
                            to: CoreRecipient::Source,
                        }],
                        sorcery_speed: true,
                        per_turn: 0,
                        conditions: Vec::new(),
                        once_ever: false,
                        activators: None,
                        from_hand: false,
                        cycling: false,
                        from_graveyard: false,
                        from_exile: false,
                        keyword: None,
                        reduction: None,
                        text: render::ability_text(self.card, a, self.lookup),
                    })
                }
                // CR 702.167a: "[Cost], Exile this artifact, Exile [the
                // materials] from among permanents you control and/or cards
                // in your graveyard: Return this card transformed under its
                // owner's control. Craft only as a sorcery."
                Mechanic::Craft(m, cost) => {
                    let mut materials: Vec<antikythera_core::card::ObjFilter> =
                        m.filters.iter().map(|f| self.filter(f)).collect();
                    if materials.is_empty() {
                        materials.push(antikythera_core::card::ObjFilter::default());
                    }
                    if let [f] = materials.as_slice() {
                        materials = vec![f.clone(); usize::from(m.count.max(1))];
                    }
                    let f = antikythera_core::card::Craft {
                        materials,
                        or_more: m.more,
                    };
                    AbilityDef::Activated(ActivatedAbility {
                        counted: false,
                        cost: CoreCost {
                            mana: cost.clone(),
                            exile_this: true,
                            craft: Some(Box::new(f)),
                            ..CoreCost::default()
                        },
                        targets: Vec::new(),
                        effects: vec![CoreEffect::ReturnTransformed],
                        sorcery_speed: true,
                        per_turn: 0,
                        conditions: Vec::new(),
                        once_ever: false,
                        activators: None,
                        from_hand: false,
                        cycling: false,
                        from_graveyard: false,
                        from_exile: false,
                        keyword: None,
                        reduction: None,
                        text: render::ability_text(self.card, a, self.lookup),
                    })
                }
                Mechanic::Saddle(n) => AbilityDef::Activated(ActivatedAbility {
                    counted: false,
                    cost: CoreCost {
                        crew: *n,
                        ..CoreCost::default()
                    },
                    targets: Vec::new(),
                    effects: vec![CoreEffect::BecomeSaddled],
                    sorcery_speed: true,
                    per_turn: 0,
                    conditions: Vec::new(),
                    once_ever: false,
                    activators: None,
                    from_hand: false,
                    cycling: false,
                    from_graveyard: false,
                    from_exile: false,
                    keyword: None,
                    reduction: None,
                    text: render::ability_text(self.card, a, self.lookup),
                }),
                // CR 702.128a, 702.129a: "[Cost], Exile this card from your
                // graveyard: Create a token that's a copy of it, except
                // ... Activate only as a sorcery."
                Mechanic::Embalm(_)
                | Mechanic::Eternalize(_)
                | Mechanic::KeywordCost(crate::ast::CostKeyword::Eternalize, _) => {
                    let Some(token) = self.token else {
                        return self.err("the token is missing");
                    };
                    let cost = match m {
                        Mechanic::Embalm(c) | Mechanic::Eternalize(c) => CoreCost {
                            mana: c.clone(),
                            exile_self: true,
                            ..CoreCost::default()
                        },
                        // "Eternalize—{2}{W}{W}, Discard a card."
                        Mechanic::KeywordCost(_, c) => {
                            if c.tap || c.sacrifice.is_some() {
                                return self.err("an eternalize cost of mana and a discard");
                            }
                            CoreCost {
                                exile_self: true,
                                ..self.cost(c)
                            }
                        }
                        _ => unreachable!("matched"),
                    };
                    self.keyword_ability(
                        a,
                        cost,
                        Vec::new(),
                        vec![CoreEffect::CreateToken {
                            token,
                            count: Num::N(1),
                            who: CoreRecipient::You,
                            tapped: false,
                            attached: None,
                        }],
                        None,
                    )
                }
                // CR 702.141a: "[Cost], Exile this card from your
                // graveyard: For each opponent, create a token copy that
                // attacks that opponent this turn if able. They gain haste.
                // Sacrifice them at the beginning of the next end step.
                // Activate only as a sorcery." One token: the game has one
                // opponent, and "attacks this turn if able" is attacking
                // whatever it can.
                Mechanic::Encore(cost) => {
                    let Some(token) = self.token else {
                        return self.err("the token is missing");
                    };
                    let sacrifice =
                        self.pool
                            .register_ability(AbilityDef::Triggered(TriggeredAbility {
                                limit: antikythera_core::card::TurnLimit::None,
                                from_graveyard: false,
                                from_exile: false,
                                trigger: TriggerSpec::BeginningOfStep {
                                    step: antikythera_core::turn::Step::End,
                                    whose: Who::Any,
                                },
                                condition: None,
                                targets: Vec::new(),
                                effects: vec![CoreEffect::Sacrifice {
                                    what: CoreRecipient::SameObject,
                                }],
                            }));
                    self.keyword_ability(
                        a,
                        CoreCost {
                            mana: cost.clone(),
                            exile_self: true,
                            ..CoreCost::default()
                        },
                        Vec::new(),
                        vec![
                            CoreEffect::CreateToken {
                                token,
                                count: Num::N(1),
                                who: CoreRecipient::You,
                                tapped: false,
                                attached: None,
                            },
                            CoreEffect::Grant {
                                keywords: KeywordSet::NONE
                                    .with(antikythera_core::card::Keyword::Haste)
                                    .with(antikythera_core::card::Keyword::MustAttack),
                                to: CoreRecipient::CreatedTokens,
                            },
                            CoreEffect::Delayed {
                                ability: sacrifice,
                                about: CoreRecipient::CreatedTokens,
                                this_turn: false,
                                watch_source: false,
                            },
                        ],
                        None,
                    )
                }
                // CR 702.154a: "As this creature attacks, you may tap up to
                // one untapped creature you control that you didn't choose
                // to attack with and that either has haste or has been
                // under your control continuously since this turn began.
                // When you do, this creature gets +X/+0 until end of turn,
                // where X is the tapped creature's power." Approximated as
                // an attack trigger (the choice is made as it resolves).
                Mechanic::Enlist => AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::Attacks(CoreTriggerObj::This),
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![CoreEffect::YouMay(vec![CoreEffect::ChooseAct {
                        act: antikythera_core::card::ChooseAct::Enlist,
                        filter: antikythera_core::card::ObjFilter::creatures(),
                        count: Num::N(1),
                        up_to: false,
                    }])],
                }),
                // CR 702.115a: "Whenever this creature deals combat damage
                // to a player, that player exiles the top card of their
                // library."
                Mechanic::Ingest => AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::DealsCombatDamageToPlayer(CoreTriggerObj::This),
                    condition: None,
                    targets: Vec::new(),
                    effects: vec![CoreEffect::ExileTop {
                        who: CoreRecipient::TriggeringPlayer,
                        count: antikythera_core::card::Num::N(1),
                        face: antikythera_core::card::ExileFace::Up,
                    }],
                }),
                // CR 702.101a: "Whenever you cast a spell, you may pay
                // {W/B}. If you do, each opponent loses 1 life and you gain
                // life equal to the total life lost this way."
                // CR 702.174b: "When this permanent enters, if its gift
                // cost was paid, [effect]."
                Mechanic::Gift(kind) => AbilityDef::Triggered(TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    from_graveyard: false,
                    from_exile: false,
                    trigger: TriggerSpec::Enters(CoreTriggerObj::This),
                    condition: Some(antikythera_core::card::Condition::Kicked),
                    targets: Vec::new(),
                    effects: self.gift_effects(*kind)?,
                }),
                Mechanic::Extort => {
                    let Some(i) = self.extort else {
                        return self.err("extort's count is missing");
                    };
                    let expanded = extort(i);
                    return self.ability(&expanded);
                }
                // "Echo—..." is paid as the trigger resolves: mana (waterbend
                // too), life, and discarded cards only. Any other part
                // would be dropped, so it is an error.
                Mechanic::EchoCost(cost)
                    if *cost
                        != crate::ast::Cost {
                            mana: cost.mana.clone(),
                            life: cost.life,
                            discard: cost.discard,
                            waterbend: cost.waterbend,
                            discard_random: cost.discard_random,
                            order: cost.order.clone(),
                            ..Default::default()
                        }
                        // "Echo—Sacrifice two lands." (Skizzik Surger).
                        && *cost
                            != crate::ast::Cost {
                                sacrifice: cost.sacrifice.clone(),
                                count: cost.count,
                                order: cost.order.clone(),
                                ..Default::default()
                            } =>
                {
                    return self.err(
                        "an echo cost may be only mana (or waterbend), life, and discarded cards",
                    );
                }
                // "Ward—...": a cost of the parts the ward trigger pays as
                // it resolves (CR 702.21a); any other part would be
                // dropped, so it is an error.
                Mechanic::WardCost(cost) if !ward_payable(cost) => {
                    return self.err(
                        "a ward cost may be only mana (or waterbend), life, discarded cards, sacrificed permanents, collect evidence, and blight",
                    );
                }
                Mechanic::WardAlts(alts)
                    if alts.iter().any(|a| !ward_payable(&a.cost)) || alts.is_empty() =>
                {
                    return self.err(
                        "a ward cost may be only mana (or waterbend), life, discarded cards, sacrificed permanents, collect evidence, and blight",
                    );
                }
                // CR 702.23a: "Whenever this creature becomes blocked, it
                // gets +N/+N until end of turn for each creature blocking it
                // beyond the first." (CR 702.23b: counted as it resolves.)
                Mechanic::Rampage(n) => {
                    let Some(i) = self.rampage else {
                        return self.err("rampage's count is missing");
                    };
                    let n = i32::try_from(*n).unwrap_or(0);
                    let expanded = Ability::Triggered {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: Trigger::BecomesBlocked(TriggerObj::This),
                        condition: None,
                        targets: Vec::new(),
                        effects: vec![Sentence::new(vec![crate::ast::Effect::PumpVar {
                            power: n,
                            toughness: n,
                            times: Num::Count(i),
                            to: Recipient::Source,
                        }])],
                    };
                    return self.ability(&expanded);
                }
                // CR 702.91a: "Whenever this creature attacks, each other
                // attacking creature gets +1/+0 until end of turn."
                Mechanic::BattleCry => {
                    // A granted battle cry (`gains ability { battle cry }`):
                    // the group made here.
                    if self.battle_cry.is_none() {
                        let f = self.filter(&crate::ast::Filter {
                            types: vec![antikythera_core::card::CardType::Creature],
                            attacking: true,
                            relation: antikythera_core::card::Relation::Other,
                            ..crate::ast::Filter::default()
                        });
                        let id = self.pool.intern_filter(f);
                        self.groups.push(id);
                        self.implied.push(None);
                        self.battle_cry = u16::try_from(self.groups.len() - 1).ok();
                    }
                    let Some(g) = self.battle_cry else {
                        return self.err("battle cry's group is missing");
                    };
                    let expanded = Ability::Triggered {
                        limit: antikythera_core::card::TurnLimit::None,
                        from_graveyard: false,
                        from_exile: false,
                        trigger: Trigger::Attacks(TriggerObj::This),
                        condition: None,
                        targets: Vec::new(),
                        effects: vec![Sentence::new(vec![crate::ast::Effect::Pump {
                            power: 1,
                            toughness: 0,
                            to: Recipient::Group(g),
                        }])],
                    };
                    return self.ability(&expanded);
                }
                other => {
                    let expanded = expand_mechanic(other);
                    return self.ability(&expanded);
                }
            },
            Ability::CombatTax {
                scope,
                generic,
                per,
                cond,
            } => {
                let condition = cond.as_ref().map(|c| {
                    let c = self.static_cond(c);
                    self.pool.intern_condition(c)
                });
                AbilityDef::CombatTax(antikythera_core::card::CombatTax {
                    scope: *scope,
                    generic: *generic,
                    per: *per,
                    condition,
                })
            }
            Ability::PowerUpAgain => AbilityDef::PowerUpAgain,
            Ability::ExhaustAgain => AbilityDef::ExhaustAgain,
            Ability::CantBeSacrificed { .. } => AbilityDef::CantBeSacrificed,
            // "You can't sacrifice Treasure tokens.": the permanents its
            // controller controls can't be sacrificed (CR 701.21a).
            Ability::YouCantSacrifice(f) => {
                let mut filter = f.clone();
                filter.set_who(Some(antikythera_core::card::Who::You));
                self.ability(&Ability::Static {
                    filter,
                    mods: vec![Mod::AddAbility(Box::new(Ability::CantBeSacrificed {
                        token: true,
                    }))],
                    condition: None,
                    cond_first: false,
                    cond_if: false,
                    instead: false,
                    otherwise: Vec::new(),
                })?
            }
            Ability::HandSize { whose, delta, set } => AbilityDef::HandSize {
                whose: *whose,
                delta: *delta,
                set: *set,
            },
            // CR 721.2a-b: "As long as this permanent has N or more charge
            // counters on it, it has [abilities] and is a creature with
            // base power and toughness [P/T]" (the card's own P/T).
            // CR 716.2a: "{R}{G}: Level 2" is activated only as a sorcery,
            // and only while the Class is level 1: it is an ability of the
            // level 1 stage alone.
            Ability::ClassLevel { level, cost } => AbilityDef::Activated(ActivatedAbility {
                counted: false,
                cost: CoreCost {
                    mana: cost.clone(),
                    ..CoreCost::default()
                },
                targets: Vec::new(),
                effects: vec![CoreEffect::BecomeStage(level - 1)],
                sorcery_speed: true,
                per_turn: 0,
                conditions: Vec::new(),
                once_ever: false,
                activators: None,
                from_hand: false,
                cycling: false,
                from_graveyard: false,
                from_exile: false,
                keyword: None,
                reduction: None,
                text: render::ability_text(self.card, a, self.lookup),
            }),
            // CR 719.2a: "At the beginning of your end step, if <condition>
            // and this Case is not solved, it becomes solved." It is an
            // ability of the unsolved stage alone.
            Ability::ToSolve(cond) => {
                let c = self.static_cond(cond);
                let i = self.pool.intern_condition(c);
                AbilityDef::Triggered(antikythera_core::card::TriggeredAbility {
                    limit: antikythera_core::card::TurnLimit::None,
                    trigger: TriggerSpec::BeginningOfStep {
                        step: antikythera_core::turn::Step::End,
                        whose: antikythera_core::card::Who::You,
                    },
                    condition: Some(antikythera_core::card::Condition::Static(i)),
                    targets: Vec::new(),
                    effects: vec![CoreEffect::BecomeStage(1)],
                    from_graveyard: false,
                    from_exile: false,
                })
            }
            Ability::Solved(inner) => return self.ability(inner),
            Ability::StationLevel { n, keywords } => {
                let mut mods = Vec::new();
                if self.card.pt.is_some() {
                    mods.push(Mod::AddTypes(vec![antikythera_core::card::CardType::Creature]));
                }
                mods.push(Mod::AddKeywords(keywords.clone()));
                return self.ability(&Ability::Static {
                    filter: crate::ast::Filter::this(),
                    mods,
                    condition: Some(StaticCond::SourceCounters {
                        kind: antikythera_core::card::CounterKind::Charge,
                        n: *n,
                        at_least: true,
                    }),
                    cond_first: false,
                    cond_if: false,
                    instead: false,
                    otherwise: Vec::new(),
                });
            }
            Ability::ExtraVote { optional } => AbilityDef::ExtraVote {
                optional: *optional,
            },
            Ability::AsTurnedFaceUp { kind, n, .. } => {
                AbilityDef::AsTurnedFaceUp { kind: *kind, n: *n }
            }
            Ability::CastFree {
                spells,
                from_hand,
                max,
                limit,
            } => AbilityDef::CastFree {
                spells: self.filter(spells),
                from_hand: *from_hand,
                max: max.as_ref().map(|c| self.count_expr(c)),
                limit: *limit,
            },
            Ability::CardGrant {
                filter,
                zone,
                players,
                each,
                grant,
                cond,
            } => {
                use antikythera_core::card::GrantedWay;
                let hand = *zone == antikythera_core::state::Zone::Hand;
                let grant = match grant {
                    crate::ast::Granted::Flashback(c) if !hand => GrantedWay::Flashback(c.clone()),
                    crate::ast::Granted::Mayhem(c) if !hand => GrantedWay::Mayhem(c.clone()),
                    crate::ast::Granted::Warp(c) if hand => GrantedWay::Warp(c.clone()),
                    crate::ast::Granted::Miracle(c) if hand => GrantedWay::Miracle(c.clone()),
                    crate::ast::Granted::Retrace if !hand => GrantedWay::Retrace,
                    crate::ast::Granted::Foretell if hand => GrantedWay::Foretell,
                    crate::ast::Granted::Sneak(c) if !hand => GrantedWay::Sneak(c.clone()),
                    crate::ast::Granted::JumpStart if !hand => GrantedWay::JumpStart,
                    crate::ast::Granted::BeamMeUp if !hand => GrantedWay::BeamMeUp,
                    crate::ast::Granted::Cast(r) if !hand => GrantedWay::Cast(r.clone()),
                    crate::ast::Granted::Ability(a) => {
                        let def = self.ability(a)?;
                        match &def {
                            AbilityDef::Activated(ab)
                                if (hand && ab.from_hand) || (!hand && ab.from_graveyard) => {}
                            _ => {
                                return self.err(
                                    "a card grant's ability must be activated from the cards' zone",
                                );
                            }
                        }
                        GrantedWay::Ability(self.pool.register_ability(def))
                    }
                    _ => {
                        return self.err(
                            "flashback and mayhem are granted in a graveyard, warp and miracle in a hand",
                        );
                    }
                };
                let condition = match cond {
                    Some(c) => {
                        let c = self.static_cond(c);
                        Some(self.pool.intern_condition(c))
                    }
                    None => None,
                };
                AbilityDef::CardGrant(Box::new(antikythera_core::card::CardGrant {
                    cards: self.filter(filter),
                    zone: *zone,
                    players: *players,
                    each: *each,
                    grant,
                    condition,
                }))
            }
            Ability::PlayFromTop {
                lands,
                spells,
                once,
                more,
            } => {
                let condition = match &more.cond {
                    Some(c) => {
                        let c = self.static_cond(c);
                        Some(self.pool.intern_condition(c))
                    }
                    None => None,
                };
                AbilityDef::PlayFromTop {
                    lands: *lands,
                    spells: spells.as_ref().map(|f| self.filter(f)),
                    once: *once,
                    more: antikythera_core::card::TopPlayMore {
                        look: more.look,
                        condition,
                        flash: more.flash,
                        life: more.life,
                        counter: more.counter,
                        lands_filtered: more.lands_filtered,
                    },
                }
            }
            Ability::PlayExiled {
                lands,
                spells,
                your_turn,
                owned,
                look,
                more,
            } => AbilityDef::PlayExiled {
                lands: *lands,
                spells: spells.as_ref().map(|f| self.filter(f)),
                your_turn: *your_turn,
                owned: *owned,
                look: *look,
                more: antikythera_core::card::PlayExiledMore {
                    spend: if more.any_type {
                        antikythera_core::card::SpendAs::AnyType
                    } else if more.any_color {
                        antikythera_core::card::SpendAs::AnyColor
                    } else {
                        antikythera_core::card::SpendAs::Normal
                    },
                    flash: more.flash,
                    condition: more.condition.as_deref().map(|c| {
                        let c = self.static_cond(c);
                        self.pool.intern_condition(c)
                    }),
                    finality: more.finality,
                    life: more.life,
                    remove: more.remove,
                    once: more.once,
                    free: more.free,
                    this_turn: more.this_turn,
                    counter: more.counter,
                    not_owned: more.not_owned,
                },
            },
            Ability::TopRevealed {
                players,
                hands,
                opponents,
            } => AbilityDef::TopRevealed {
                players: *players,
                hands: *hands,
                opponents: *opponents,
            },
            Ability::MayLook {
                top,
                face_down,
                opponents,
            } => AbilityDef::MayLook {
                top: *top,
                face_down: *face_down,
                opponents: *opponents,
            },
            Ability::CrewsAs {
                saddles,
                toughness,
                plus,
            } => AbilityDef::CrewsAs {
                saddles: *saddles,
                toughness: *toughness,
                plus: *plus,
            },
            Ability::SelfCost { .. }
            | Ability::TargetCost { .. }
            | Ability::CondCost { .. }
            | Ability::Affinity(_) => {
                return self.err("a cost reduction of the spell itself is not an ability");
            }
        })
    }
}

/// The token Fabricate creates (CR 702.123a).
const SERVO: &str = "1/1 colorless Servo artifact creature";
/// The token afterlife creates (CR 702.135a).
const AFTERLIFE_SPIRIT: &str = "1/1 white and black Spirit creature with flying";
/// The token living weapon creates (CR 702.92a).
const GERM: &str = "0/0 black Phyrexian Germ creature";
/// The token job select creates (CR 702.182a).
const HERO: &str = "1/1 colorless Hero creature";
/// The token For Mirrodin! creates (CR 702.163a).
const REBEL: &str = "2/2 red Rebel creature";
/// The token recruit creates (CR 701.70a).
const HUMAN_SOLDIER: &str = "1/1 white Human Soldier creature";
/// The token Incubate creates (CR 701.53a, 111.10i).
const INCUBATOR: &str = "Incubator";

/// Why a static ability can't have condition `c`, if it can't: a part the
/// layers never find true, or a count only a resolving effect has.
fn static_refusal(c: &StaticCondition) -> Option<&'static str> {
    match c {
        StaticCondition::Not(a) | StaticCondition::AsCast(a) => static_refusal(a),
        StaticCondition::Or(a, b) | StaticCondition::And(a, b) => {
            static_refusal(a).or_else(|| static_refusal(b))
        }
        StaticCondition::NotTheirTurn => {
            Some("\"it's not their turn\" has no \"they\" in a static ability")
        }
        StaticCondition::ThatPlayer(_) => Some("\"that player\" has no player in a static ability"),
        StaticCondition::SharedCreatureType(_) => Some(
            "\"creatures that share a creature type\" is judged where it is read, not by a static ability",
        ),
        StaticCondition::SourceHistory(
            antikythera_core::card::SourceHistory::DamagedOpponentThisTurn
            | antikythera_core::card::SourceHistory::AttackedOrBlockedThisTurn
            | antikythera_core::card::SourceHistory::AttackedThisTurn,
        ) => Some(
            "this turn's attacks, blocks and damage are judged where they are read, not by a static ability",
        ),
        StaticCondition::Attacking { .. } => Some(
            "\"a creature is attacking\" is judged by effects and triggers, not by a static ability",
        ),
        StaticCondition::TriggerIs(_) | StaticCondition::TriggerAttachedTo(_) => {
            Some("a static ability has no triggering object")
        }
        StaticCondition::SourceDamagedThatPlayer(_) => {
            Some("\"that player\" has no player in a static ability")
        }
        StaticCondition::NotBeingDeclaredAttacker => {
            Some("\"being declared as an attacker\" is judged as a trigger fires")
        }
        StaticCondition::HostCombatDamagedCreature => {
            Some("this turn's combat damage is judged where it is read, not by a static ability")
        }
        StaticCondition::CardsInExile(_) => Some(
            "\"there are N cards in exile\" is judged where it is read, not by a static ability's layers",
        ),
        StaticCondition::ThatLostLife => Some("a static ability has no targeted player"),
        StaticCondition::WonClash => Some("a static ability has no clash"),
        StaticCondition::YouControlGreaterMv { .. }
        | StaticCondition::TargetControllerPoison { .. } => Some("a static ability has no targets"),
        StaticCondition::OpponentHasMoreBy { .. } | StaticCondition::MoreThanEach(_) => Some(
            "a comparison with each player's count is judged where it is read, not by a static ability",
        ),
        StaticCondition::DefenderMostLife | StaticCondition::YouDefending => {
            Some("a static ability has no attacker")
        }
        StaticCondition::ThatLife { .. } => Some(
            "\"that player's life\" has no player in a static ability: write `your life` or `opponent life`",
        ),
        StaticCondition::CountAtLeast(n, _) if !n.in_static() => {
            Some("a static ability can't use this count: it exists only while an effect resolves")
        }
        _ => None,
    }
}

/// Soulbond's two triggers (CR 702.95a): as this creature enters
/// (`triggering` false: pair it with a creature chosen), and as another
/// creature its controller controls enters (pair it with that one).
fn soulbond_trigger(triggering: bool) -> Ability {
    let trigger = if triggering {
        Trigger::Enters(TriggerObj::Filter(Filter {
            types: vec![antikythera_core::card::CardType::Creature],
            who: Some(Who::You),
            relation: antikythera_core::card::Relation::Other,
            ..Default::default()
        }))
    } else {
        Trigger::Enters(TriggerObj::This)
    };
    Ability::Triggered {
        limit: antikythera_core::card::TurnLimit::None,
        from_graveyard: false,
        from_exile: false,
        trigger,
        condition: None,
        targets: Vec::new(),
        effects: vec![Sentence::new(vec![Effect::Soulbond { triggering }])],
    }
}

/// Unleash's "This permanent can't block as long as it has a +1/+1 counter
/// on it." (CR 702.98a).
/// An equip ability for this cost (CR 702.6a): attach to the target as a
/// sorcery.
fn equip_ability(cost: Cost, targets: &[Target]) -> Ability {
    Ability::Activated {
        cost: Cost {
            sorcery: true,
            ..cost
        },
        targets: targets.to_vec(),
        effects: vec![Sentence::new(vec![crate::ast::Effect::Attach {
            what: Recipient::Source,
            to: Recipient::Target(0),
        }])],
        equip: true,
        cycling: false,
    }
}

pub(crate) fn unleash_static() -> AbilityDef {
    AbilityDef::Static(StaticAbility {
        affected: ObjFilter::this(),
        parts: vec![Modification::AddKeywords(KeywordSet::of([
            antikythera_core::card::Keyword::CantBlock,
        ]))],
        condition: Some(StaticCondition::SourceCounters {
            kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
            n: 1,
            at_least: true,
        }),
    })
}

/// Extort's triggered ability (CR 702.101a), `i` the card's count of the
/// life lost this way.
fn extort(i: u8) -> Ability {
    use crate::ast::{Effect as E, Join};
    let pay = E::YouMay(vec![Sentence::new(vec![E::Pay {
        mana: antikythera_core::mana::ManaCost::parse("{W/B}").expect("a mana cost"),
        life: 0,
        any_times: false,
        life_count: None,
        max_times: 0,
    }])]);
    let drain = Sentence {
        effects: vec![
            E::LoseLife {
                amount: Num::N(1),
                who: Recipient::EachOpponent,
            },
            E::GainLife {
                amount: Num::Count(i),
                who: Recipient::You,
            },
        ],
        label: None,
        para: false,
        eot_first: false,
        lasting: None,
        then_first: false,
        per_opponent: false,
        per_player: false,
        joins: vec![Join::And],
    };
    Ability::Triggered {
        limit: antikythera_core::card::TurnLimit::None,
        from_graveyard: false,
        from_exile: false,
        trigger: Trigger::CastsSpell {
            whose: Who::You,
            noncreature: false,
            instant_or_sorcery: false,
            or_copy: false,
        },
        condition: None,
        targets: Vec::new(),
        effects: vec![
            Sentence::new(vec![pay]),
            Sentence::new(vec![E::IfYouDo(vec![drain])]),
        ],
    }
}

/// What a keyword ability with a parameter stands for, as an ordinary
/// ability (CR 702).
#[allow(clippy::too_many_lines)] // one arm per mechanic
fn expand_mechanic(m: &Mechanic) -> Ability {
    use crate::ast::{Effect as E, Join};
    let one = |e: E| vec![Sentence::new(vec![e])];
    match m {
        // CR 702.100a: "Whenever a creature you control enters, if that
        // creature's power is greater than this creature's power and/or
        // that creature's toughness is greater than this creature's
        // toughness, put a +1/+1 counter on this creature."
        // CR 702.191a: "Whenever you cast a spell, if the amount of mana
        // spent to cast that spell is greater than this creature's power or
        // this creature's toughness, put a +1/+1 counter on this creature."
        Mechanic::Increment => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::CastsSpell {
                whose: Who::You,
                noncreature: false,
                instant_or_sorcery: false,
                or_copy: false,
            },
            condition: Some(crate::ast::TrigCond::Core(
                antikythera_core::card::Condition::Increments,
            )),
            targets: Vec::new(),
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: Num::N(1),
                to: Recipient::Source,
            }),
        },
        Mechanic::Evolve => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Enters(TriggerObj::Filter(Filter {
                types: vec![antikythera_core::card::CardType::Creature],
                who: Some(Who::You),
                ..Filter::default()
            })),
            condition: Some(crate::ast::TrigCond::Core(
                antikythera_core::card::Condition::Evolves,
            )),
            targets: Vec::new(),
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: Num::N(1),
                to: Recipient::Source,
            }),
        },
        // CR 702.124j: "When this permanent enters, target player may
        // search their library for a card named [name], reveal it, put it
        // into their hand, then shuffle."
        Mechanic::PartnerWith(name) => {
            let text = format!(
                "card \"Partner\" {{\n  triggered when this enters: target player may search card named {name:?} reveal to hand\n}}"
            );
            let mut cards = crate::parse(&text).expect("partner with's expansion parses");
            cards.remove(0).abilities.remove(0)
        }
        // CR 702.181a: "Whenever this creature attacks, create N tapped
        // and attacking 1/1 red Warrior creature tokens. Sacrifice them at
        // the beginning of the next end step."
        Mechanic::Mobilize(n) => {
            let mut cards = crate::parse(MOBILIZE).expect("mobilize's expansion parses");
            let mut a = cards.remove(0).abilities.remove(0);
            if let Ability::Triggered { effects, .. } = &mut a {
                if let Some(E::CreateToken { count, .. }) = effects[0].effects.first_mut() {
                    *count = *n;
                }
                effects.insert(1, Sentence::new(vec![E::CreatedAttack]));
            }
            a
        }
        // CR 702.135a: "When this creature dies, create N 1/1 white and
        // black Spirit creature tokens with flying."
        Mechanic::Afterlife(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Dies(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::CreateToken {
                token: AFTERLIFE_SPIRIT.to_string(),
                count: Num::N(*n),
                tapped: false,
                attacking: false,
                who: None,
                it_has: false,
                attached: None,
                sized: None,
                blocking: None,
            }),
        },
        // CR 702.134a: "Whenever this creature attacks, put a +1/+1
        // counter on target attacking creature with lesser power."
        Mechanic::Mentor => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Attacks(TriggerObj::This),
            condition: None,
            targets: vec![Target::Filter(Filter {
                types: vec![antikythera_core::card::CardType::Creature],
                attacking: true,
                same: Some(crate::ast::SameRef::LesserPower),
                ..Filter::default()
            })],
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: Num::N(1),
                to: Recipient::Target(0),
            }),
        },
        // CR 702.92a: "When this Equipment enters, create a 0/0 black
        // Phyrexian Germ creature token, then attach this Equipment to it."
        // CR 702.182a: job select likewise, a "1/1 colorless Hero creature".
        Mechanic::LivingWeapon | Mechanic::JobSelect => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Enters(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: vec![Sentence {
                effects: vec![
                    E::CreateToken {
                        token: if matches!(m, Mechanic::JobSelect) {
                            HERO
                        } else {
                            GERM
                        }
                        .to_string(),
                        count: Num::N(1),
                        tapped: false,
                        attacking: false,
                        who: None,
                        it_has: false,
                        attached: None,
                        sized: None,
                        blocking: None,
                    },
                    E::Attach {
                        what: Recipient::Source,
                        to: Recipient::CreatedObject,
                    },
                ],
                label: None,
                para: false,
                eot_first: false,
                lasting: None,
                then_first: false,
                per_opponent: false,
                per_player: false,
                joins: vec![Join::Then],
            }],
        },
        // CR 702.77a: "[Cost], Discard this card: Put N +1/+1 counters on
        // target creature."
        Mechanic::Reinforce(n, cost) => Ability::Activated {
            cost: Cost {
                mana: cost.clone(),
                discard_self: true,
                ..Default::default()
            },
            targets: vec![Target::Filter(Filter {
                types: vec![antikythera_core::card::CardType::Creature],
                ..Filter::default()
            })],
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: n.map_or(Num::X, Num::N),
                to: Recipient::Target(0),
            }),
            equip: false,
            cycling: false,
        },
        // CR 702.45a: bushido X, X counted as the ability resolves.
        Mechanic::BushidoX(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BlocksOrBlocked(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::PumpVar {
                power: 1,
                toughness: 1,
                times: *n,
                to: Recipient::Source,
            }),
        },
        Mechanic::Bushido(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BlocksOrBlocked(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::Pump {
                power: i32::try_from(*n).unwrap_or(0),
                toughness: i32::try_from(*n).unwrap_or(0),
                to: Recipient::Source,
            }),
        },
        // CR 702.70a: "Whenever this creature deals combat damage to a
        // player, that player gets N poison counters."
        Mechanic::Poisonous(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::DealsCombatDamageToPlayer(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::AddPoison {
                count: Num::N(*n),
                who: Recipient::TriggeringPlayer,
            }),
        },
        // CR 702.68a: "Whenever this creature attacks and isn't blocked,
        // it gets +N/+0 until end of turn."
        Mechanic::Frenzy(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::AttacksUnblocked(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::Pump {
                power: i32::try_from(*n).unwrap_or(0),
                toughness: 0,
                to: Recipient::Source,
            }),
        },
        // CR 702.64a: "If a source would deal damage to this creature,
        // prevent N of that damage." A static `prevent next N` prevents N
        // of each event (see `Replacement::PreventNext`).
        Mechanic::Absorb(n) => Ability::Replacement(crate::ast::Replacement {
            event: crate::ast::Replaces::Damage {
                from: None,
                to: crate::ast::Affects::This,
                combat: None,
                wording: crate::ast::DamageWording::default(),
            },
            outcome: antikythera_core::card::Replacement::PreventNext(Num::N(*n)),
            then: Vec::new(),
            token: None,
            wording: crate::ast::ThenWording::Sentence,
            cond: None,
            may: false,
        }),
        // CR 702.39a: "Whenever this creature attacks, you may have target
        // creature defending player controls untap and block this creature
        // this turn if able."
        Mechanic::Provoke => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Attacks(TriggerObj::This),
            condition: None,
            targets: vec![Target::Filter(Filter {
                types: vec![antikythera_core::card::CardType::Creature],
                who: Some(Who::Opponents),
                defending: true,
                ..Filter::default()
            })],
            effects: one(E::YouMay(vec![Sentence::new(vec![
                E::Untap {
                    to: vec![Recipient::Target(0)],
                    you: false,
                },
                E::BlocksIfAble {
                    blocker: Recipient::Target(0),
                    attacker: Recipient::Source,
                },
            ])])),
        },
        // CR 702.189a: "Whenever this creature attacks, add N {R}. Until
        // end of combat, you don't lose this mana as steps and phases end."
        Mechanic::Firebending(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Attacks(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::Firebend(*n)),
        },
        Mechanic::Afflict(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BecomesBlocked(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: one(E::LoseLife {
                amount: Num::N(*n),
                who: Recipient::DefendingPlayer,
            }),
        },
        // CR 702.43a: "When this dies, you may put its +1/+1 counters on
        // target artifact creature." (The counters it enters with are the
        // card's `modular`.)
        Mechanic::Modular(_) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Dies(TriggerObj::This),
            condition: None,
            targets: vec![Target::Filter(Filter {
                types: vec![
                    antikythera_core::card::CardType::Artifact,
                    antikythera_core::card::CardType::Creature,
                ],
                ..Default::default()
            })],
            effects: one(E::YouMay(one(E::MoveSourceCounters {
                to: Recipient::Target(0),
            }))),
        },
        // CR 702.58a: "Whenever another creature enters, if this permanent
        // has a +1/+1 counter on it, you may move a +1/+1 counter from this
        // permanent onto that creature." (The counters it enters with are
        // the card's `graft`.)
        Mechanic::Graft(_) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Enters(TriggerObj::Filter(Filter {
                types: vec![antikythera_core::card::CardType::Creature],
                relation: antikythera_core::card::Relation::Other,
                ..Default::default()
            })),
            condition: Some(crate::ast::TrigCond::Static(StaticCond::SourceCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                n: 1,
                at_least: true,
            })),
            targets: Vec::new(),
            effects: one(E::YouMay(one(E::MoveCounters {
                from: Recipient::Source,
                to: Recipient::TriggeringIt,
                kind: Some(antikythera_core::card::CounterKind::PlusOnePlusOne),
                count: Some(1),
                moved: false,
            }))),
        },
        // CR 702.63a: "At the beginning of your upkeep, if this permanent
        // has a time counter on it, remove a time counter from it" and
        // "When the last time counter is removed from this permanent,
        // sacrifice it." The sacrifice is part of the upkeep trigger here
        // rather than a trigger of its own: it happens as the last counter
        // is removed this way (not when another effect removes it).
        Mechanic::Vanishing(_) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BeginningOfStep {
                step: antikythera_core::turn::Step::Upkeep,
                whose: Who::You,
            },
            condition: Some(crate::ast::TrigCond::Static(StaticCond::SourceCounters {
                kind: antikythera_core::card::CounterKind::Time,
                n: 1,
                at_least: true,
            })),
            targets: Vec::new(),
            effects: vec![
                Sentence::new(vec![E::RemoveCounters {
                    kind: antikythera_core::card::CounterKind::Time,
                    count: Num::N(1),
                    to: Recipient::Source,
                }]),
                Sentence::new(vec![E::IfCondition(
                    StaticCond::SourceCounters {
                        kind: antikythera_core::card::CounterKind::Time,
                        n: 0,
                        at_least: false,
                    },
                    one(E::Sacrifice {
                        what: Recipient::Source,
                    }),
                    crate::ast::IfWording::Lead,
                )]),
            ],
        },
        Mechanic::Soulbond => soulbond_trigger(false),
        // CR 702.32a: "At the beginning of your upkeep, remove a fade
        // counter from this permanent. If you can't, sacrifice the
        // permanent." (The counters it enters with are the card's
        // `fading`.)
        Mechanic::Fading(_) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BeginningOfStep {
                step: antikythera_core::turn::Step::Upkeep,
                whose: Who::You,
            },
            condition: None,
            targets: Vec::new(),
            effects: vec![
                Sentence::new(vec![E::IfCondition(
                    StaticCond::SourceCounters {
                        kind: antikythera_core::card::CounterKind::Fade,
                        n: 0,
                        at_least: false,
                    },
                    one(E::Sacrifice {
                        what: Recipient::Source,
                    }),
                    crate::ast::IfWording::Lead,
                )]),
                Sentence::new(vec![E::RemoveCounters {
                    kind: antikythera_core::card::CounterKind::Fade,
                    count: Num::N(1),
                    to: Recipient::Source,
                }]),
            ],
        },
        // CR 702.86a: "Whenever this creature attacks, defending player
        // sacrifices N permanents of their choice."
        Mechanic::Annihilator(n) => keyword_expansion(0, *n, None),
        // CR 702.59a: "When a creature is put into your graveyard from the
        // battlefield, you may pay [cost]. If you do, return this card
        // from your graveyard to your hand. Otherwise, exile this card."
        Mechanic::Recover(c) => keyword_expansion(1, 0, Some(c)),
        // CR 702.149a: "Whenever this creature and at least one other
        // creature with power greater than this creature's power attack,
        // put a +1/+1 counter on this creature."
        Mechanic::Training => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Attacks(TriggerObj::This),
            condition: Some(crate::ast::TrigCond::Core(
                antikythera_core::card::Condition::Trains,
            )),
            targets: Vec::new(),
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: Num::N(1),
                to: Recipient::Source,
            }),
        },
        // CR 702.105a: "Whenever this creature attacks the player with the
        // most life or tied for most life, put a +1/+1 counter on this
        // creature."
        Mechanic::Dethrone => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Attacks(TriggerObj::This),
            condition: Some(crate::ast::TrigCond::Core(
                antikythera_core::card::Condition::Dethrones,
            )),
            targets: Vec::new(),
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: Num::N(1),
                to: Recipient::Source,
            }),
        },
        // CR 702.121a: "Whenever this creature attacks, it gets +1/+1
        // until end of turn for each opponent you attacked with a creature
        // this combat." With one opponent, +1/+1 if that player was
        // attacked.
        Mechanic::Melee => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Attacks(TriggerObj::This),
            condition: Some(crate::ast::TrigCond::Core(
                antikythera_core::card::Condition::AttackedOpponent,
            )),
            targets: Vec::new(),
            effects: one(E::Pump {
                power: 1,
                toughness: 1,
                to: Recipient::Source,
            }),
        },
        // CR 702.163a: "When this Equipment enters, create a 2/2 red Rebel
        // creature token, then attach this Equipment to it."
        Mechanic::ForMirrodin => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Enters(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: vec![Sentence {
                effects: vec![
                    E::CreateToken {
                        token: REBEL.to_string(),
                        count: Num::N(1),
                        tapped: false,
                        attacking: false,
                        who: None,
                        it_has: false,
                        attached: None,
                        sized: None,
                        blocking: None,
                    },
                    E::Attach {
                        what: Recipient::Source,
                        to: Recipient::CreatedObject,
                    },
                ],
                label: None,
                para: false,
                eot_first: false,
                lasting: None,
                then_first: false,
                per_opponent: false,
                per_player: false,
                joins: vec![Join::Then],
            }],
        },
        // CR 702.176a: "At the beginning of your end step, if this
        // permanent's impending cost was paid and it has a time counter on
        // it, remove a time counter from it."
        Mechanic::Impending(..) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BeginningOfStep {
                step: antikythera_core::turn::Step::End,
                whose: Who::You,
            },
            condition: Some(crate::ast::TrigCond::Static(StaticCond::Impending)),
            targets: Vec::new(),
            effects: vec![Sentence::new(vec![E::RemoveCounters {
                kind: antikythera_core::card::CounterKind::Time,
                count: Num::N(1),
                to: Recipient::Source,
            }])],
        },
        // CR 702.24a.
        Mechanic::CumulativeUpkeep(cost) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BeginningOfStep {
                step: antikythera_core::turn::Step::Upkeep,
                whose: Who::You,
            },
            condition: None,
            targets: Vec::new(),
            effects: one(E::CumulativeUpkeep(cost.clone())),
        },
        Mechanic::CumulativeUpkeepCost(cost) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BeginningOfStep {
                step: antikythera_core::turn::Step::Upkeep,
                whose: Who::You,
            },
            condition: None,
            targets: Vec::new(),
            effects: one(E::CumulativeUpkeepCost(Box::new(cost.clone()))),
        },
        // CR 702.46a: "return target Spirit card with mana value X or
        // less", X counted as the target is chosen.
        Mechanic::SoulshiftX(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Dies(TriggerObj::This),
            condition: None,
            targets: vec![Target::GraveyardCard {
                filter: Filter {
                    subtypes: vec!["Spirit".to_string()],
                    status: antikythera_core::card::StatusQuals {
                        bound: Some(antikythera_core::card::StatBound {
                            stat: antikythera_core::card::Stat::ManaValue,
                            cmp: antikythera_core::card::Cmp::AtMost,
                            n: *n,
                            strict: false,
                        }),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                who: Who::You,
                graveyards: false,
            }],
            effects: one(E::YouMay(one(E::ReturnToHand {
                what: vec![Recipient::Target(0)],
                owner_hand: false,
                your_hand: false,
                put: false,
            }))),
        },
        Mechanic::Soulshift(n) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::Dies(TriggerObj::This),
            condition: None,
            targets: vec![Target::GraveyardCard {
                filter: Filter {
                    subtypes: vec!["Spirit".to_string()],
                    mana_value: Some((
                        antikythera_core::card::Cmp::AtMost,
                        u8::try_from(*n).unwrap_or(u8::MAX),
                    )),
                    ..Default::default()
                },
                who: Who::You,
                graveyards: false,
            }],
            effects: one(E::YouMay(one(E::ReturnToHand {
                what: vec![Recipient::Target(0)],
                owner_hand: false,
                your_hand: false,
                put: false,
            }))),
        },
        Mechanic::Ward(cost) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::TargetedByOpponent,
            condition: None,
            targets: Vec::new(),
            effects: one(E::CounterUnlessPays {
                to: Recipient::TriggeringObject,
                mana: cost.clone(),
                x: Num::N(0),
                dest: crate::ast::CounteredTo::Graveyard,
                discard: 0,
            }),
        },
        // "Ward—Sacrifice a creature." (CR 702.21a): the player may
        // sacrifice one as it resolves.
        Mechanic::WardCost(cost) if ward_sacrifice(cost).is_some() => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            trigger: Trigger::TargetedByOpponent,
            condition: None,
            from_graveyard: false,
            from_exile: false,
            targets: Vec::new(),
            effects: one(E::UnlessSacrifices {
                payer: Recipient::TriggeringController { that: false },
                filter: ward_sacrifice(cost).cloned().unwrap_or_default(),
                or_discard: false,
                discard_first: false,
                or_life: 0,
                effect: Box::new(E::Counter {
                    to: Recipient::TriggeringObject,
                    dest: crate::ast::CounteredTo::Graveyard,
                }),
            }),
        },
        // "Ward—Pay 3 life." (CR 702.21a).
        Mechanic::WardCost(cost) if ward_simple(cost) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            trigger: Trigger::TargetedByOpponent,
            condition: None,
            from_graveyard: false,
            from_exile: false,
            targets: Vec::new(),
            effects: one(E::UnlessPays {
                payer: Recipient::TriggeringController { that: false },
                mana: cost.mana.clone(),
                life: cost.life,
                discard: cost.discard,
                waterbend: cost.waterbend,
                discard_random: cost.discard_random,
                both: true,
                energy: 0,
                x: Num::X,
                effect: Box::new(E::Counter {
                    to: Recipient::TriggeringObject,
                    dest: crate::ast::CounteredTo::Graveyard,
                }),
            }),
        },
        // "Ward—Sacrifice three permanents.", "Ward—Collect evidence 4.",
        // "Ward—Pay life equal to this creature's power.", "Ward—Discard a
        // card or pay {2}." (CR 702.21a): any cost, paid in full or not
        // at all as the trigger resolves.
        Mechanic::WardCost(_) | Mechanic::WardAlts(_) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            trigger: Trigger::TargetedByOpponent,
            condition: None,
            from_graveyard: false,
            from_exile: false,
            targets: Vec::new(),
            effects: one(E::UnlessPaysCost {
                payer: Recipient::TriggeringController { that: false },
                alts: match m {
                    Mechanic::WardAlts(alts) => alts.clone(),
                    Mechanic::WardCost(cost) => vec![crate::ast::WardAlt {
                        cost: cost.clone(),
                        ..Default::default()
                    }],
                    _ => Vec::new(),
                },
                effect: Box::new(E::Counter {
                    to: Recipient::TriggeringObject,
                    dest: crate::ast::CounteredTo::Graveyard,
                }),
            }),
        },
        Mechanic::Echo(cost) => expand_mechanic(&Mechanic::EchoCost(crate::ast::Cost {
            mana: cost.clone(),
            ..Default::default()
        })),
        // CR 702.30a: "Echo—Discard a card."
        Mechanic::EchoCost(cost) => Ability::Triggered {
            limit: antikythera_core::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: Trigger::BeginningOfStep {
                step: antikythera_core::turn::Step::Upkeep,
                whose: Who::You,
            },
            condition: Some(crate::ast::TrigCond::Core(
                antikythera_core::card::Condition::EchoDue,
            )),
            targets: Vec::new(),
            effects: vec![Sentence {
                effects: vec![
                    E::ClearEcho,
                    // "Echo—Sacrifice two lands." (Skizzik Surger): a cost
                    // of any kind.
                    if cost.sacrifice.is_some() {
                        E::UnlessPaysCost {
                            payer: Recipient::You,
                            alts: vec![crate::ast::WardAlt {
                                cost: cost.clone(),
                                life: None,
                                poison: 0,
                                you: false,
                            }],
                            effect: Box::new(E::Sacrifice {
                                what: Recipient::Source,
                            }),
                        }
                    } else {
                        E::UnlessPays {
                            payer: Recipient::You,
                            mana: cost.mana.clone(),
                            life: cost.life,
                            discard: cost.discard,
                            waterbend: cost.waterbend,
                            discard_random: cost.discard_random,
                            both: true,
                            energy: 0,
                            x: Num::X,
                            effect: Box::new(E::Sacrifice {
                                what: Recipient::Source,
                            }),
                        }
                    },
                ],
                label: None,
                para: false,
                eot_first: false,
                lasting: None,
                then_first: false,
                per_opponent: false,
                per_player: false,
                joins: vec![Join::Then],
            }],
        },
        Mechanic::Unearth(cost) => Ability::Activated {
            cost: Cost {
                mana: cost.clone(),
                sorcery: true,
                from_graveyard: true,
                ..Default::default()
            },
            targets: Vec::new(),
            effects: vec![Sentence {
                effects: vec![
                    E::ReturnToBattlefield {
                        what: Recipient::Source,
                        counters: None,
                        tapped: false,
                        under_you: false,
                        under_opponent: false,
                        attached: None,
                        put: false,
                        attacking: false,
                        additional: false,
                        more: None,
                        if_creature: false,
                        if_creature_late: false,
                        if_creature_way: false,
                        transformed: false,
                        owners: false,
                        front_up: false,
                        first: false,
                        enters_attacking: false,
                        no_zone: false,
                    },
                    E::Grant {
                        keywords: vec![antikythera_core::card::Keyword::Haste],
                        to: Recipient::Source,
                        each: false,
                        no_also: false,
                        each_combat: false,
                    },
                    // CR 702.84a: "If it would leave the battlefield,
                    // exile it instead of putting it anywhere else."
                    E::ExileOnLeave {
                        what: Recipient::Source,
                        granted: false,
                    },
                    E::Delayed {
                        about: Recipient::Source,
                        trigger: Trigger::BeginningOfStep {
                            step: antikythera_core::turn::Step::End,
                            whose: Who::Any,
                        },
                        effects: one(E::Exile {
                            what: vec![Recipient::SameObject],
                        }),
                        trigger_first: false,
                        this_turn: false,
                        it: false,
                        dies_word: crate::ast::DiesWord::That,
                        closed: false,
                        own_targets: None,
                    },
                ],
                label: None,
                para: false,
                eot_first: false,
                lasting: None,
                then_first: false,
                per_opponent: false,
                per_player: false,
                joins: vec![Join::And, Join::And],
            }],
            equip: false,
            cycling: false,
        },
        Mechanic::Crew(n) | Mechanic::CrewOnce(n) => {
            // The Vehicle keeps its printed power and toughness (CR
            // 301.7a).
            Ability::Activated {
                cost: Cost {
                    crew: *n,
                    per_turn: u8::from(matches!(m, Mechanic::CrewOnce(_))),
                    ..Default::default()
                },
                targets: Vec::new(),
                effects: one(E::Animate {
                    to: Recipient::Source,
                    types: vec![
                        antikythera_core::card::CardType::Artifact,
                        antikythera_core::card::CardType::Creature,
                    ],
                    subtypes: Vec::new(),
                    pt: None,
                    base: false,
                    colors: Vec::new(),
                    keywords: Vec::new(),
                    indefinite: false,
                    loses_abilities: false,
                    in_addition: false,
                    is_word: false,
                    ability: None,
                    supertype: None,
                    name: None,
                    gains: false,
                    bare: false,
                }),
                equip: false,
                cycling: false,
            }
        }
        // CR 702.87a: "[Cost]: Put a level counter on this permanent.
        // Activate only as a sorcery."
        Mechanic::LevelUp(cost) => Ability::Activated {
            cost: Cost {
                mana: cost.clone(),
                sorcery: true,
                ..Default::default()
            },
            targets: Vec::new(),
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::Level,
                count: Num::N(1),
                to: Recipient::Source,
            }),
            equip: false,
            cycling: false,
        },
        Mechanic::Outlast(cost) => Ability::Activated {
            cost: Cost {
                mana: cost.clone(),
                tap: true,
                sorcery: true,
                ..Default::default()
            },
            targets: Vec::new(),
            effects: one(E::AddCounters {
                kind: antikythera_core::card::CounterKind::PlusOnePlusOne,
                count: Num::N(1),
                to: Recipient::Source,
            }),
            equip: false,
            cycling: false,
        },
        Mechanic::Toxic(_)
        | Mechanic::Bloodthirst(_)
        | Mechanic::Evoke(_)
        | Mechanic::Madness(_)
        | Mechanic::Mayhem(_)
        | Mechanic::Foretell(_)
        | Mechanic::Plot(_)
        | Mechanic::Gift(_)
        | Mechanic::Sneak(_)
        | Mechanic::Harmonize(_)
        | Mechanic::WebSlinging(_)
        | Mechanic::Suspend(..)
        | Mechanic::Entwine(_)
        | Mechanic::Escape(..)
        | Mechanic::EscapesWith(_)
        | Mechanic::EscapesWithInstead(_)
        | Mechanic::CounterChoice(..)
        | Mechanic::CounterChoiceTwo(..)
        | Mechanic::KickedWith(..)
        | Mechanic::Buyback(_)
        | Mechanic::BuybackCost(_)
        | Mechanic::KeywordCost(..)
        | Mechanic::MorphCost(_)
        | Mechanic::Morph(_)
        | Mechanic::Megamorph(_)
        | Mechanic::Disguise(_)
        | Mechanic::DisguiseLess(..)
        | Mechanic::Ninjutsu(_)
        | Mechanic::Scavenge(_)
        | Mechanic::Dash(_)
        | Mechanic::Warp(_)
        | Mechanic::WarpLife(..)
        | Mechanic::WarpGraveyard
        | Mechanic::BlitzGraveyard
        | Mechanic::Bestow(_)
        | Mechanic::Mutate(_)
        | Mechanic::MutateGraveyard
        | Mechanic::Overload(_)
        | Mechanic::Splice(_)
        | Mechanic::SpliceCost(_)
        | Mechanic::SpliceInstantSorcery(_)
        | Mechanic::Embalm(_)
        | Mechanic::Encore(_)
        | Mechanic::Craft(..)
        | Mechanic::Eternalize(_)
        | Mechanic::Backup(_)
        | Mechanic::Offspring(_)
        | Mechanic::Strive(_)
        | Mechanic::StriveUnlabeled(_)
        | Mechanic::Bargain
        | Mechanic::Conspire
        | Mechanic::Compleated
        | Mechanic::Casualty(_)
        | Mechanic::Dredge(_)
        | Mechanic::Storm
        | Mechanic::Gravestorm
        | Mechanic::Awaken(..)
        | Mechanic::Assist
        | Mechanic::Myriad
        | Mechanic::Prototype(..)
        | Mechanic::Blitz(_)
        | Mechanic::Escalate(_)
        | Mechanic::Prowl(_)
        | Mechanic::Miracle(_)
        | Mechanic::Emerge(_)
        | Mechanic::Offering(_)
        | Mechanic::BattleCry
        | Mechanic::Rampage(_)
        | Mechanic::Replicate(_)
        | Mechanic::Multikicker(_)
        | Mechanic::Disturb(_)
        | Mechanic::GraveyardExile
        | Mechanic::Teamwork(_)
        | Mechanic::Ripple(_)
        | Mechanic::Ascend
        | Mechanic::Storied
        | Mechanic::StartYourEngines
        | Mechanic::BecomesDay
        | Mechanic::Daybound
        | Mechanic::Nightbound
        | Mechanic::Fabricate(_)
        | Mechanic::Hideaway(_)
        | Mechanic::Renown(_)
        | Mechanic::Unleash
        | Mechanic::Haunt
        | Mechanic::ReadAhead
        | Mechanic::Champion(_)
        | Mechanic::Reconfigure(_)
        | Mechanic::Cleave(..)
        | Mechanic::Devour(..)
        | Mechanic::ExileEnters(..)
        | Mechanic::Amplify(_)
        | Mechanic::Tribute(_)
        | Mechanic::Station
        | Mechanic::Transmute(_)
        | Mechanic::Sunburst
        | Mechanic::ModularSunburst
        | Mechanic::BloodthirstX
        | Mechanic::Extort
        | Mechanic::Riot
        | Mechanic::Retrace
        | Mechanic::Ingest
        | Mechanic::Enlist
        | Mechanic::JumpStart
        | Mechanic::BeamMeUp(_)
        | Mechanic::Surge(_)
        | Mechanic::Freerunning(_)
        | Mechanic::Spectacle(_)
        | Mechanic::Saddle(_) => unreachable!("not an expansion"),
    }
}

/// The group of `e`'s `1 card exiled with this` recipient, if it acts on
/// one (`Recipient::OneExiledWith`).
fn one_exiled_with(e: &Effect) -> Option<(u16, bool)> {
    let one = |r: &Recipient| match r {
        Recipient::OneExiledWith(i, _) => Some((*i, false)),
        Recipient::RandomExiledWith(i) => Some((*i, true)),
        _ => None,
    };
    match e {
        Effect::ReturnToHand { what, .. } => what.iter().find_map(one),
        Effect::ReturnToBattlefield { what, .. } => one(what),
        Effect::BecomeCopy { of, .. } => one(of),
        _ => None,
    }
}

/// The token embalm or eternalize (CR 702.128a, 702.129a) makes of the
/// card: a copy of it, except a white (black) Zombie with no mana cost
/// (eternalize: 4/4). The token's copiable values are these (CR 707.9b),
/// so it is a definition of its own, keyed `"<name> (token)"`.
/// CR 607.2a: when one of a card's abilities says "the exiled card"
/// (Journey to Nowhere's "When this enchantment leaves the battlefield,
/// return the exiled card ..."), the card's triggered abilities that exile
/// are linked to it: they remember what they exiled.
#[allow(clippy::too_many_lines)] // one check per way a card refers to its exile
fn link_exiles(def: &mut antikythera_core::card::CardDef) {
    use antikythera_core::card::AbilityDef;
    // "cards exiled with this artifact", "cards exiled with Rona": every
    // card its abilities exile is linked to the permanent (the engine
    // records them as the abilities resolve).
    if def.oracle_text.contains("exiled with") {
        def.links_exile = true;
    }
    // "the exiled cards used to craft it" (CR 702.167c): the materials
    // are linked to the permanent the craft ability returned.
    if def.oracle_text.contains("used to craft") {
        def.links_exile = true;
    }
    // "This creature gets +X/+Y, where X is the exiled creature card's
    // power ..." (Phyrexian Ingester, imprint): what its abilities exile.
    if def.oracle_text.contains("the exiled creature card's") {
        def.links_exile = true;
    }
    // "with the same name as the exiled card", "that shares a card type
    // with the exiled card" (a filter's `SameOf::Exiled`): what its
    // abilities exile.
    if def.oracle_text.contains("as the exiled card")
        || def.oracle_text.contains("with the exiled card")
    {
        def.links_exile = true;
    }
    // "Your opponents can't cast spells with the same name as the exiled
    // card." (Ixalan's Binding): what its abilities exile.
    if def.abilities.iter().any(|a| {
        matches!(
            a,
            AbilityDef::PlayerStatic {
                kind: antikythera_core::card::PlayerStaticKind::ExiledName { .. },
                ..
            }
        )
    }) {
        def.links_exile = true;
    }
    // "Add one mana of any of the exiled cards' colors." (Pit of
    // Offerings): what its abilities exile.
    if def.abilities.iter().any(|a| {
        a.all_effects()
            .iter()
            .any(|e| matches!(e, CoreEffect::AddManaExiledColors))
    }) {
        def.links_exile = true;
    }
    // "As long as ..., you may cast the exiled card" (Null Summoner): a
    // permission to play what its abilities exile.
    if def
        .abilities
        .iter()
        .any(|a| matches!(a, AbilityDef::PlayExiled { more, .. } if more.counter.is_none()))
    {
        def.links_exile = true;
    }
    // "When this creature leaves the battlefield, return the exiled card
    // to its owner's hand." (Mesmeric Fiend): what its abilities exile.
    if def.abilities.iter().any(|a| {
        a.all_effects().iter().any(|e| {
            matches!(
                e,
                CoreEffect::ReturnToHand {
                    what: CoreRecipient::ExiledCard
                }
            )
        })
    }) {
        def.links_exile = true;
    }
    // "When this Vehicle leaves the battlefield, the exiled card's owner
    // manifests dread." (Unidentified Hovership), "... creates an X/X
    // blue Illusion creature token, where X is the mana value of the
    // exiled card" (Skyclave Apparition): what its abilities exile.
    if def.oracle_text.contains("the exiled card's owner") {
        def.links_exile = true;
    }
    // "You may copy the exiled card." (Isochron Scepter): what its
    // imprint ability exiles.
    if def.abilities.iter().any(|a| {
        a.all_effects().iter().any(|e| {
            matches!(
                e,
                CoreEffect::CastCopy {
                    what: CoreRecipient::ExiledCard,
                    ..
                }
            )
        })
    }) {
        def.links_exile = true;
    }
    // "When that token leaves the battlefield, put the exiled card into
    // your hand." (Ugin, the Ineffable): in a delayed ability, what its
    // ability exiled.
    if def
        .oracle_text
        .contains("put the exiled card into your hand")
        && def.abilities.iter().any(|a| {
            a.all_effects()
                .iter()
                .any(|e| matches!(e, CoreEffect::ExileTop { .. }))
        })
    {
        def.links_exile = true;
    }
    // "return the exiled cards to their owner's graveyard" (Gravegouger).
    if def.abilities.iter().any(|a| {
        a.all_effects().iter().any(|e| {
            matches!(
                e,
                CoreEffect::PutInGraveyard {
                    what: CoreRecipient::ExiledCard
                }
            )
        })
    }) {
        def.links_exile = true;
    }
    // "This artifact has all activated abilities of the exiled card"
    // (Territory Forge): what its abilities exile.
    if def.abilities.iter().any(|a| {
        matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| matches!(m,
            antikythera_core::card::Modification::AddActivatedOf(f)
                if matches!(**f, antikythera_core::card::CountExpr::ExiledWith(_)))))
    }) {
        def.links_exile = true;
    }
    let refers = def.abilities.iter().any(|a| {
        a.all_effects().iter().any(|e| {
            matches!(
                e,
                CoreEffect::ReturnToBattlefield {
                    what: CoreRecipient::ExiledCard,
                    ..
                } | CoreEffect::CreateTokenCopy {
                    of: CoreRecipient::ExiledCard,
                    ..
                }
            )
        })
    });
    if !refers {
        return;
    }
    // "exile a land you control" (a choice, not a target): what the
    // resolution exiles is linked to the permanent (Wormfang Newt).
    if def.abilities.iter().any(|a| {
        matches!(a, AbilityDef::Triggered(_))
            && a.all_effects().iter().any(|e| {
                matches!(
                    e,
                    CoreEffect::ChooseAct {
                        act: antikythera_core::card::ChooseAct::Exile,
                        ..
                    }
                )
            })
    }) {
        def.links_exile = true;
    }
    for a in &mut def.abilities {
        if let AbilityDef::Triggered(t) = a {
            for e in &mut t.effects {
                if let CoreEffect::Exile { what } = *e {
                    *e = CoreEffect::ExileLinked { what, until: false };
                }
                // "you may exile target nonland permanent ... and all other
                // permanents with the same name as that permanent"
                // (Detention Sphere): an optional exile is linked too.
                if let CoreEffect::YouMay(inner) = e {
                    for e in inner {
                        if let CoreEffect::Exile { what } = *e {
                            *e = CoreEffect::ExileLinked { what, until: false };
                        }
                    }
                }
            }
        }
    }
}

fn derived_token(card: &Card) -> Option<Card> {
    let (color, pt) = card.abilities.iter().find_map(|a| match a {
        Ability::Mechanic(Mechanic::Embalm(_)) => Some((Some(Color::White), None)),
        Ability::Mechanic(Mechanic::Encore(_)) => Some((None, None)),
        Ability::Mechanic(
            Mechanic::Eternalize(_) | Mechanic::KeywordCost(crate::ast::CostKeyword::Eternalize, _),
        ) => Some((Some(Color::Black), Some((4, 4)))),
        Ability::Mechanic(Mechanic::Offspring(_)) => Some((None, Some((1, 1)))),
        _ => None,
    })?;
    let mut t = card.clone();
    t.kind = Kind::Token;
    t.display_name = Some(card.name.clone());
    t.name = format!("{} (token)", card.name);
    t.oracle_id = None;
    if let Some(color) = color {
        t.cost = antikythera_core::mana::ManaCost::default();
        t.color_indicator = Some(vec![color]);
        if !t.subtypes.iter().any(|s| s == "Zombie") {
            t.subtypes.insert(0, "Zombie".to_string());
        }
    }
    if pt.is_some() {
        t.pt = pt;
    }
    // A token in a graveyard ceases to exist (CR 704.5d), and a token copy
    // was never cast with offspring: the keyword that made it does nothing
    // on it.
    t.abilities.retain(|a| {
        !matches!(
            a,
            Ability::Mechanic(
                Mechanic::Embalm(_)
                    | Mechanic::Eternalize(_)
                    | Mechanic::KeywordCost(crate::ast::CostKeyword::Eternalize, _)
                    | Mechanic::Offspring(_)
                    | Mechanic::Encore(_)
            )
        )
    });
    Some(t)
}

/// An ability without its ability word.
fn unlabeled(a: &Ability) -> &Ability {
    match a {
        Ability::Labeled { ability, .. } => unlabeled(ability),
        other => other,
    }
}

/// Split multi-choice mana abilities so each compiles to one
/// `TapForMana`.
pub fn split_mana(card: &mut Card) {
    let mut out = Vec::with_capacity(card.abilities.len());
    for a in card.abilities.drain(..) {
        match a {
            Ability::Mana(m) if m.len() > 1 => {
                for one in m {
                    out.push(Ability::Mana(vec![one]));
                }
            }
            Ability::RestrictedMana { mana, restriction } if mana.len() > 1 => {
                for one in mana {
                    out.push(Ability::RestrictedMana {
                        mana: vec![one],
                        restriction: restriction.clone(),
                    });
                }
            }
            other => out.push(other),
        }
    }
    card.abilities = out;
    // A face's own ("Old-Growth Grove": "{T}: Add {B} or {G}.").
    for f in &mut card.faces {
        split_mana(f);
    }
}

impl From<Mana> for Ability {
    fn from(m: Mana) -> Self {
        Ability::Mana(vec![m])
    }
}

/// `deal 4 damage instead`: damage without a recipient goes where the
/// sentence before dealt its damage ("it deals 4 damage instead").
fn same_damage_recipients(effects: &[Sentence], before: &Sentence) -> Vec<Sentence> {
    let earlier = before.effects.iter().find_map(|e| match e {
        Effect::DealDamage { to, .. } => Some(to.clone()),
        _ => None,
    });
    let mut out = effects.to_vec();
    if let Some(earlier) = earlier {
        for s in &mut out {
            for e in &mut s.effects {
                if let Effect::DealDamage { to, .. } = e
                    && to.is_empty()
                {
                    to.clone_from(&earlier);
                }
            }
        }
    }
    out
}

/// A spell or mode that starts "Choose target player.": "They may discard
/// up to X cards. Then they draw a card for each card discarded this way."
/// (Mishra's Command): "they" is that player, the first target (CR
/// 608.2c), as there is no triggering player.
fn chooses_player_first(targets: &[Target], effects: &[Sentence]) -> bool {
    // "Target opponent reveals their hand. You choose a nonland card from
    // it. Exile that card. If ..., they lose 1 life." (Check for Traps):
    // "they" is the target player.
    matches!(
        effects.first().and_then(|s| s.effects.first()),
        Some(
            Effect::ChooseTarget(Recipient::Target(0))
                | Effect::DiscardChosen {
                    who: Recipient::Target(0),
                    exile: Some(false),
                    ..
                }
                // "Target opponent sacrifices a creature of their choice.
                // If they can't, they lose 2 life ..." (Invoke Despair):
                // "they" is the target.
                | Effect::SacrificeChosen {
                    who: Recipient::Target(0),
                    ..
                }
        )
    ) && matches!(
        targets.first().map(Target::base),
        Some(Target::Spec(TargetSpec::Player | TargetSpec::Opponent))
    )
}

/// CR 608.2c: an "instead" sentence's back references read the earlier
/// instruction it replaces, which doesn't happen. "Creatures target player
/// controls get -1/-1 until end of turn. If this spell was kicked, those
/// creatures get -2/-2 until end of turn instead." (Marsh Casualties):
/// "those creatures" is the earlier group. "... deals damage equal to the
/// sacrificed creature's power to any target. If the sacrificed creature
/// was a Giant, this creature deals twice that much damage instead."
/// (Surtland Flinger): "that much" is the earlier amount.
fn instead_reads_base(base: &[CoreEffect], alt: &mut Vec<CoreEffect>) {
    use antikythera_core::card::Recipient as R;
    let group = match base {
        [
            CoreEffect::Pump { to, .. }
            | CoreEffect::PumpVar { to, .. }
            | CoreEffect::Destroy { to }
            | CoreEffect::DealDamage { to, .. },
        ] if matches!(
            to,
            R::Group(_) | R::EachCreature | R::EachCreatureYouControl | R::EachPermanentYouControl
        ) =>
        {
            Some(*to)
        }
        _ => None,
    };
    if let Some(g) = group {
        for e in alt.iter_mut() {
            if let CoreEffect::Pump { to, .. }
            | CoreEffect::PumpVar { to, .. }
            | CoreEffect::Destroy { to }
            | CoreEffect::DealDamage { to, .. } = e
                && *to == R::ThoseObjects
            {
                *to = g;
            }
        }
    }
    if let [CoreEffect::DealDamage { amount, .. }] = base
        && !matches!(
            amount,
            antikythera_core::card::Num::ThatMuch | antikythera_core::card::Num::ThatMuchTimes(_)
        )
        && alt.iter().any(|e| {
            matches!(
                e,
                CoreEffect::DealDamage {
                    amount: antikythera_core::card::Num::ThatMuch
                        | antikythera_core::card::Num::ThatMuchTimes(_),
                    ..
                }
            )
        })
    {
        let then = std::mem::take(alt);
        alt.push(CoreEffect::FixAmount { n: *amount, then });
    }
}

/// "historic" (CR 700.6): an artifact, a legendary, or a Saga, one
/// alternative each; `None` for a filter without the word.
fn historic(f: &Filter) -> Option<Filter> {
    let i = f.subtypes.iter().position(|s| s == crate::ast::HISTORIC)?;
    let mut base = f.clone();
    base.subtypes.remove(i);
    let mut saga = base.clone();
    saga.subtypes.push("Saga".to_string());
    let mut legendary = base.clone();
    legendary
        .supertypes
        .push(antikythera_core::card::Supertype::Legendary);
    legendary.or = Some(Box::new(saga));
    let mut artifact = base;
    artifact
        .types
        .push(antikythera_core::card::CardType::Artifact);
    artifact.or = Some(Box::new(legendary));
    Some(artifact)
}

/// How the ability's targets as written map to the engine's.
#[derive(Copy, Clone, Default)]
#[allow(clippy::struct_excessive_bools)] // independent flags of what is compiled
struct TargetMap {
    /// The variable group's index and the number of targets, when it
    /// isn't the last target: the engine takes a variable group's targets
    /// to the end of the list, so it is compiled last and the targets
    /// after it move up one.
    group: Option<(usize, usize)>,
    /// Optional targets written right after the group and joined to it
    /// ("Any number of target enchanted creatures you control and up to
    /// one other target creature you control each deal damage ... to
    /// target creature you don't control", Graceful Takedown): they move
    /// with it, just before it, so the two are one run of targets at the
    /// end of the list (optional targets after the others, CR 601.2c).
    ups: usize,
    /// Inside a kicked spell's "instead" with its own targets: how many
    /// targets the kicked spell doesn't have (`CardDef::kicked_drops`).
    shift: usize,
    /// "When this enters, destroy target permanent an opponent controls.
    /// They create a Treasure token." (Vraska, the Cutting Glare): the
    /// triggering player is you, so "they" is the first target's
    /// controller (CR 608.2c).
    they_target: bool,
    /// Compiling a `for each opponent, ...` sentence: "that player" is the
    /// opponent (two players), not the triggering player.
    per_opponent: bool,
    /// "Enchanted permanent's controller sacrifices a nonland permanent of
    /// their choice, then that player loses 1 life." (Strangling Grasp):
    /// "that player" later in the sentence is the player who sacrificed.
    that_player: Option<CoreRecipient>,
    /// Compiling a spell's effects: it has no triggering object.
    spell: bool,
    /// In a spell, after "you may put a creature card from your hand onto
    /// the battlefield": "That creature gains haste. Sacrifice that
    /// creature at the beginning of the next end step." (Through the
    /// Breach) is the creature put there, not a triggering object.
    put_creature: bool,
    /// A kicked spell's `CardDef::kicked_drops`: after "If this spell was
    /// kicked, choose target creature instead.", a later "its controller"
    /// names the kicked target as written (`kicked_drops` or more), which
    /// is the engine's first target either way (Expel the Unworthy).
    kicked: Option<usize>,
    /// Compiling a delayed ability with no targets of its own: the
    /// creating ability's target it is about (`delayed target 1:`), or
    /// `usize::MAX` for another recipient. "that spell's mana value",
    /// "that creature's toughness" of that target read the triggering
    /// object (CR 603.7c): the delayed ability has no targets to read.
    delayed_about: Option<usize>,
}

/// "N or more events of this kind this turn" (`StaticCondition::Happened`).
fn at_least(kind: TurnEvent, who: TurnWho, n: u32) -> StaticCondition {
    StaticCondition::Happened {
        count: TurnCount::of(kind, who),
        cmp: antikythera_core::card::Cmp::AtLeast,
        n,
    }
}

/// "N or more events of this kind about objects matching the filter
/// this turn" (`TurnCount::filter`), yours.
fn listed(kind: TurnEvent, filter: ObjFilter, n: u32, other: bool) -> StaticCondition {
    StaticCondition::Happened {
        count: TurnCount {
            other,
            filter: Some(Box::new(filter)),
            ..TurnCount::of(kind, TurnWho::You)
        },
        cmp: antikythera_core::card::Cmp::AtLeast,
        n,
    }
}

/// "You've cast N or more spells matching the filter this turn" (with
/// `other`, besides the source).
fn cast_this_turn(filter: ObjFilter, n: u32, other: bool) -> StaticCondition {
    listed(TurnEvent::Cast, filter, n, other)
}

/// "You haven't cast a spell (from your hand) this turn".
fn none_cast(from_hand: bool) -> StaticCondition {
    let kind = if from_hand {
        TurnEvent::CastFromHand
    } else {
        TurnEvent::Cast
    };
    StaticCondition::Happened {
        count: TurnCount::of(kind, TurnWho::You),
        cmp: antikythera_core::card::Cmp::AtMost,
        n: 0,
    }
}

/// "You've had an event of this kind about one of these card types this
/// turn" (`TurnCount::types`).
fn of_types(kind: TurnEvent, types: TypeSet) -> StaticCondition {
    StaticCondition::Happened {
        count: TurnCount {
            types,
            ..TurnCount::of(kind, TurnWho::You)
        },
        cmp: antikythera_core::card::Cmp::AtLeast,
        n: 1,
    }
}

/// The engine's index of the ability's `i`th target (`TargetMap`).
fn target_index(tmap: TargetMap, i: usize) -> usize {
    let u = tmap.ups;
    let i = match tmap.group {
        Some((m, n)) if i == m => n - 1,
        // The optional targets moved with the group, just before it.
        Some((m, n)) if i > m && i <= m + u => n - 1 - u + (i - m - 1),
        Some((m, _)) if i > m => i - 1 - u,
        _ => i,
    };
    match tmap.kicked {
        Some(n) if tmap.shift == 0 && i >= n => i - n,
        _ => i.saturating_sub(tmap.shift),
    }
}

/// Modes chosen together, as one mode: their targets and effects in
/// printed order, each later part's start in `split`, `split2`, `more`.
/// No parts is choosing no mode ("choose up to one").
fn combined_mode(parts: &[&CoreMode]) -> CoreMode {
    let mut m = CoreMode {
        targets: Vec::new(),
        effects: Vec::new(),
        text: String::new(),
        split: None,
        split2: None,
        more: Vec::new(),
        once: antikythera_core::card::ModeOnce::Any,
        name: None,
        up_to: None,
        when: None,
    };
    for (k, p) in parts.iter().enumerate() {
        let at = (
            u16::try_from(m.effects.len()).unwrap_or(u16::MAX),
            u16::try_from(m.targets.len()).unwrap_or(u16::MAX),
        );
        match k {
            0 => {}
            1 => m.split = Some(at),
            2 => m.split2 = Some(at),
            _ => m.more.push(at),
        }
        m.targets.extend(p.targets.iter().copied());
        m.effects.extend(p.effects.iter().cloned());
    }
    m.text = if parts.is_empty() {
        "no mode".to_string()
    } else {
        parts
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join(" + ")
    };
    m
}

/// The index of `label` among the card's "As this enters, choose <A> or
/// <B>" options, if it is one.
pub(crate) fn named_option(card: &Card, label: &str) -> Option<u8> {
    card.abilities.iter().find_map(|a| match a {
        Ability::AsEntersChoose {
            kind: ChoiceKind::Named(names),
            ..
        } => names
            .iter()
            .position(|n| n == label)
            .and_then(|i| u8::try_from(i).ok()),
        _ => None,
    })
}

/// A ward cost the older "unless that player pays" effect pays: mana
/// (waterbend too), life, and discarded cards of any kind.
fn ward_simple(cost: &crate::ast::Cost) -> bool {
    *cost
        == crate::ast::Cost {
            mana: cost.mana.clone(),
            life: cost.life,
            discard: cost.discard,
            waterbend: cost.waterbend,
            discard_random: cost.discard_random,
            order: cost.order.clone(),
            ..Default::default()
        }
}

/// A ward cost `Effect::UnlessPaysCost` pays in full (CR 702.21a): mana
/// (waterbend too), life, discarded cards (any filter, or at random),
/// sacrificed permanents of the payer's choice, collect evidence, blight.
fn ward_payable(cost: &crate::ast::Cost) -> bool {
    let sacrifice = match &cost.sacrifice {
        None => None,
        Some(crate::ast::SacCost::Filter(_))
            if cost.chosen == antikythera_core::card::ChosenCost::Sacrifice =>
        {
            cost.sacrifice.clone()
        }
        Some(_) => return false,
    };
    *cost
        == crate::ast::Cost {
            mana: cost.mana.clone(),
            life: cost.life,
            discard: cost.discard,
            discard_filter: cost.discard_filter.clone(),
            waterbend: cost.waterbend,
            discard_random: cost.discard_random,
            sacrifice,
            count: cost.count,
            evidence: cost.evidence,
            blight: cost.blight,
            order: cost.order.clone(),
            ..Default::default()
        }
}

/// "Ward—Sacrifice a creature.": the filter of a ward cost that is the
/// sacrifice of one permanent and nothing else.
fn ward_sacrifice(cost: &crate::ast::Cost) -> Option<&Filter> {
    match &cost.sacrifice {
        Some(crate::ast::SacCost::Filter(f))
            if cost.count <= 1
                && *cost
                    == (crate::ast::Cost {
                        sacrifice: cost.sacrifice.clone(),
                        count: cost.count,
                        order: cost.order.clone(),
                        ..Default::default()
                    }) =>
        {
            Some(f)
        }
        _ => None,
    }
}

/// Whether a sentence asks how often its ability has been activated this
/// turn (`ActivatedAbility::counted`).
fn counts_activations(s: &crate::ast::Sentence) -> bool {
    s.effects.iter().any(|e| {
        matches!(
            e,
            Effect::IfCondition(StaticCond::ActivatedThisTurn(_), _, _)
        )
    })
}

/// What a static ability's condition asks of an object that the layers
/// don't judge (`layers.rs`, `static_condition_holds`): a status the
/// condition would ignore, so it would hold whatever that state ("has
/// first strike as long as it's blocking" on an Aura, Snow Devil). `None`
/// when everything it asks is judged.
fn layers_ignore(c: &StaticCondition) -> Option<String> {
    use antikythera_core::card::StatusQuals;
    // The qualifiers each kind of condition judges in the layers.
    let check = |f: &antikythera_core::card::ObjFilter, tapped: bool, keep: StatusQuals| {
        let mut rest = f.status;
        // Judged everywhere (`is_token_ok`); "noncommander" holds for
        // everything in a game without commanders.
        rest.token = None;
        if rest.commander == Some(false) {
            rest.commander = None;
        }
        if keep.counter.is_some() {
            rest.counter = None;
        }
        rest.entered_this_turn &= !keep.entered_this_turn;
        rest.transformed &= !keep.transformed;
        rest.toxic &= !keep.toxic;
        rest.attacking_alone &= !keep.attacking_alone;
        rest.modified &= !keep.modified;
        if keep.on.is_some() {
            rest.on = None;
        }
        if f.attacking {
            Some("asks for an attacking permanent".to_string())
        } else if f.blocking {
            Some("asks for a blocking permanent".to_string())
        } else if f.damaged {
            Some("asks for a damaged permanent".to_string())
        } else if f.tapped.is_some() && !tapped {
            Some("asks for a tapped or untapped permanent".to_string())
        } else if rest.any() {
            Some(format!("asks for a status ({rest:?})"))
        } else {
            None
        }
    };
    let any_counter = StatusQuals {
        counter: Some(antikythera_core::card::CounterQual::Any),
        ..StatusQuals::default()
    };
    match c {
        StaticCondition::SourceIs(f) => check(
            f,
            true,
            StatusQuals {
                entered_this_turn: true,
                ..any_counter
            },
        ),
        StaticCondition::AttachedIs(f) => check(
            f,
            true,
            StatusQuals {
                toxic: true,
                attacking_alone: true,
                ..any_counter
            },
        ),
        // "you control five or more modified creatures" (Jugan Defends
        // the Temple): `condition_attach_ok` in the layers.
        StaticCondition::YouControl { filter, .. } => check(
            filter,
            false,
            StatusQuals {
                transformed: true,
                modified: true,
                on: Some(antikythera_core::card::OnHost::Creature),
                ..any_counter
            },
        ),
        StaticCondition::OpponentControls { filter, .. } => {
            check(filter, true, StatusQuals::default())
        }
        StaticCondition::And(a, b) | StaticCondition::Or(a, b) => {
            layers_ignore(a).or_else(|| layers_ignore(b))
        }
        StaticCondition::Not(a) => layers_ignore(a),
        _ => None,
    }
}

/// A play permission's `Rider` as the engine keeps it.
fn core_rider(rider: Option<&crate::ast::Rider>) -> antikythera_core::card::CastRider {
    rider.map_or_else(antikythera_core::card::CastRider::default, |r| {
        antikythera_core::card::CastRider {
            spend: r.spend,
            more: r.more,
            exile: r.exile,
            life: r.life,
            bottom: false,
            land_tapped: r.land_tapped,
            waterbend: r.waterbend,
            your_turn: r.your_turn,
            free_equipment: r.free_equipment,
        }
    })
}

/// "you've done all four this turn" (Avatar Aang): waterbent, earthbent,
/// firebent, and airbent this turn (`StaticCond::AllFourBent`).
#[must_use]
pub fn all_four_bent() -> StaticCondition {
    use antikythera_core::card::{TurnEvent as E, TurnWho as W};
    let one = |k| Box::new(StaticCondition::happened(k, W::You));
    StaticCondition::And(
        Box::new(StaticCondition::And(one(E::Waterbent), one(E::Earthbent))),
        Box::new(StaticCondition::And(one(E::Firebent), one(E::Airbent))),
    )
}

/// "you may exile Obzedat. If you do, return it to the battlefield under
/// its owner's control at the beginning of your next upkeep. It gains
/// haste." (Obzedat, Ghost Council): the sentence after a delayed trigger
/// that returns the source (its trigger last) grants the returned
/// permanent a keyword, so it is part of the delayed ability (the card
/// exiled until then is a new object, CR 400.7). `ss` with that sentence
/// moved inside, if there is one.
fn delayed_return_rider(ss: &[Sentence]) -> Option<Vec<Sentence>> {
    fn returns_source(e: &Effect) -> bool {
        match e {
            Effect::Delayed {
                about: Recipient::Source,
                trigger_first: false,
                effects,
                ..
            } => effects.iter().any(|s| {
                s.effects.iter().any(|e| {
                    matches!(
                        e,
                        Effect::ReturnToBattlefield {
                            what: Recipient::Source,
                            ..
                        }
                    )
                })
            }),
            Effect::IfYouDo(inner) => {
                matches!(inner.as_slice(), [s] if matches!(s.effects.as_slice(), [e] if returns_source(e)))
            }
            _ => false,
        }
    }
    fn push_into(e: &mut Effect, rider: Sentence) {
        match e {
            Effect::Delayed { effects, .. } => effects.push(rider),
            Effect::IfYouDo(inner) => {
                if let Some(e) = inner.first_mut().and_then(|s| s.effects.first_mut()) {
                    push_into(e, rider);
                }
            }
            _ => {}
        }
    }
    // "Whenever a creature you don't control dies, return it to the
    // battlefield under your control ... at the beginning of the next end
    // step. That creature is a black Zombie in addition to its other
    // colors and types." (Grave Betrayal): the returned creature is.
    fn returns_trigger(e: &Effect) -> bool {
        matches!(e, Effect::Delayed {
            about: Recipient::TriggeringObject | Recipient::TriggeringIt,
            trigger_first: false,
            effects,
            ..
        } if effects.iter().any(|s| s.effects.iter().any(|e| matches!(
            e,
            Effect::ReturnToBattlefield { .. }
        ))))
    }
    let at = ss.windows(2).position(|w| {
        (matches!(w[0].effects.as_slice(), [e] if returns_source(e))
            && w[1].effects.iter().all(|e| {
                matches!(
                    e,
                    Effect::Grant {
                        to: Recipient::Source,
                        ..
                    }
                )
            })
            && !w[1].effects.is_empty())
            || (matches!(w[0].effects.as_slice(), [e] if returns_trigger(e))
                && matches!(
                    w[1].effects.as_slice(),
                    [Effect::Animate {
                        to: Recipient::TriggeringObject
                            | Recipient::TriggeringIt
                            | Recipient::TheTriggeringObject,
                        ..
                    }]
                ))
    })?;
    let mut v = ss.to_vec();
    let rider = v.remove(at + 1);
    if let Some(e) = v[at].effects.first_mut() {
        push_into(e, rider);
    }
    Some(v)
}

/// The one keyword a `same for` sentence's grant and condition name
/// (`Effect::SameFor`): a grant of that keyword alone, if you control a
/// permanent with it.
fn same_for_keyword(base: &Effect) -> Option<Keyword> {
    let Effect::IfCondition(
        StaticCond::YouControl { filter, .. },
        inner,
        crate::ast::IfWording::After,
    ) = base
    else {
        return None;
    };
    let [s] = inner.as_slice() else { return None };
    let [Effect::Grant { keywords, .. }] = s.effects.as_slice() else {
        return None;
    };
    let [k] = keywords.as_slice() else {
        return None;
    };
    (filter.keywords.as_slice() == [*k]).then_some(*k)
}

/// `base` with `to` in place of `from` in its grant and its condition.
fn same_for_swap(base: &Effect, from: Keyword, to: Keyword) -> Effect {
    let mut e = base.clone();
    if let Effect::IfCondition(StaticCond::YouControl { filter, .. }, inner, _) = &mut e {
        for k in &mut filter.keywords {
            if *k == from {
                *k = to;
            }
        }
        for s in inner.iter_mut() {
            for x in &mut s.effects {
                if let Effect::Grant { keywords, .. } = x {
                    for k in keywords.iter_mut() {
                        if *k == from {
                            *k = to;
                        }
                    }
                }
            }
        }
    }
    e
}

/// An exert ability's attack trigger (`Ability::Exert`): its "you may"
/// exerts the source (`Effect::Exert`, CR 701.43a) rather than only
/// keeping it tapped, so "Whenever you exert a creature" sees it.
fn exert_marked(def: Result<AbilityDef, CompileError>) -> Result<AbilityDef, CompileError> {
    let mut def = def?;
    if let AbilityDef::Triggered(t) = &mut def
        && let Some(CoreEffect::YouMay(inner)) = t.effects.first_mut()
        && let Some(first) = inner.first_mut()
        && matches!(
            first,
            CoreEffect::SkipNextUntap {
                to: antikythera_core::card::Recipient::Source,
            }
        )
    {
        *first = CoreEffect::Exert;
    }
    Ok(def)
}
