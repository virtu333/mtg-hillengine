//! What a card is for, read from its definition and rules text.
//!
//! The fast policy can't simulate every card it might cast, so it sorts
//! cards into coarse roles: a counterspell is held for the opponent's
//! turn, removal wants a target that dies, a sweeper wants the opponent
//! ahead on board. The roles come from the Oracle text the engine keeps
//! with each definition, so a card the policy has never seen still gets a
//! role. They are advice for the policy only: which targets are legal and
//! what a card does is always the engine's business, and the lookahead
//! (see `search`) checks the policy's guesses by playing them out.

use std::cell::RefCell;
use std::collections::HashMap;

use antikythera_core::card::{AbilityId, CardDef, CardPool, CardRef, Keyword};
use antikythera_core::ids::PlayerId;
use antikythera_core::state::GameState;

/// Counters a spell on the stack.
pub const COUNTER: u32 = 1 << 0;
/// Removes or neutralises one opposing permanent.
pub const REMOVAL: u32 = 1 << 1;
/// Hits every creature, or most of them.
pub const SWEEPER: u32 = 1 << 2;
/// Draws or selects cards.
pub const DRAW: u32 = 1 << 3;
/// Makes one of its controller's creatures bigger for a turn.
pub const PUMP: u32 = 1 << 4;
/// Shields one of its controller's permanents for a turn.
pub const PROTECT: u32 = 1 << 5;
/// Takes a card out of the opponent's hand.
pub const DISCARD: u32 = 1 << 6;
/// Can deal damage to, or drain, the opposing player.
pub const BURN: u32 = 1 << 7;
/// Castable at instant speed: an instant, or a card with flash.
pub const FAST: u32 = 1 << 8;
pub const CREATURE: u32 = 1 << 9;
pub const LAND: u32 = 1 << 10;
pub const PERMANENT: u32 = 1 << 11;
/// Its targets are meant to be its controller's own permanents.
pub const OWN_TARGET: u32 = 1 << 12;
/// A nonland permanent that makes mana.
pub const MANA: u32 = 1 << 13;
/// Rewards its controller for casting noncreature spells (prowess and
/// the like).
pub const SPELL_PAYOFF: u32 = 1 << 14;
/// Its text is about a graveyard only (exile a card from one, return one).
pub const GRAVEYARD: u32 = 1 << 15;
/// Returns one of its controller's permanents to hand.
pub const SELF_BOUNCE: u32 = 1 << 16;
pub const PLANESWALKER: u32 = 1 << 17;
/// Has haste, or gives it.
pub const HASTE: u32 = 1 << 18;
/// Makes its controller sacrifice the creature it works through ("target
/// creature you control deals damage equal to its power to any other
/// target. Then sacrifice it").
pub const SAC_OWN: u32 = 1 << 19;
/// A permanent that rewards lands entering under its controller.
pub const LANDFALL: u32 = 1 << 20;
/// A land that is sacrificed to fetch a basic land: two lands entering
/// for one land drop, usually a turn slower.
pub const FETCH: u32 = 1 << 21;
/// Exiles one of its controller's creatures and returns it to the
/// battlefield, for the ability it has on entering (Daydream).
pub const BLINK: u32 = 1 << 22;
/// The opponent gives up a creature of their own choice.
pub const EDICT: u32 = 1 << 23;
/// Does something when it enters the battlefield (a trigger of its own).
pub const ENTERS: u32 = 1 << 24;
/// Gives an instant or sorcery card in its controller's graveyard
/// flashback for the turn.
pub const LENDS_FLASHBACK: u32 = 1 << 25;
/// With `EDICT`: the creature given up is the biggest one, not one of the
/// opponent's choice.
pub const EDICT_BEST: u32 = 1 << 26;
/// Removes by having one of its controller's creatures fight.
pub const FIGHT: u32 = 1 << 27;
/// What a spell can be cast for: a mode with none of these, beside one
/// that has some, is a makeweight.
pub const ROLES: u32 = COUNTER | REMOVAL | SWEEPER | DRAW | PUMP | PROTECT | DISCARD | BURN | GRAVEYARD | SELF_BOUNCE | SAC_OWN | BLINK;

#[derive(Clone, Copy, Debug, Default)]
pub struct Profile {
    pub flags: u32,
    pub mv: u8,
    /// What a targeted effect deals in damage or takes off toughness; 0
    /// when the text names no number, 99 when size doesn't matter (destroy,
    /// exile, return to hand).
    pub damage: u8,
    /// What a pump adds to power and toughness for the turn, or what a
    /// fight's own card adds to the fighter; (0, 0) when the card is neither or the text gives no numbers.
    pub pump: (i8, i8),
    /// What makes the card cheaper to cast than it reads (see `cost_now`).
    pub cheaper: Cheaper,
    /// What a permanent is worth beyond its size, in tenths of a point: it
    /// has abilities that pay again and again (see `engine_of`).
    pub engine: u8,
    /// The most mana one tap of a mana permanent makes; 0 for other cards.
    pub mana: u8,
    /// For a card its own text lets its owner use again from the graveyard
    /// (flashback, harmonize, "exile this card from your graveyard:"), the
    /// mana that costs plus one; 0 for other cards.
    pub again: u8,
    /// What the card takes out of a graveyard to use (`DIG_*`); 0 when
    /// nothing.
    pub digs: u8,
    /// The most mana value a card it digs up may have, where its text
    /// gives a number ("with mana value 3 or less"); 0 for no such limit.
    pub dig_cap: u8,
}

/// Brings back, copies or recasts a creature card from a graveyard.
pub const DIG_CREATURE: u8 = 1;
/// Recasts or copies an instant or sorcery card from a graveyard.
pub const DIG_SPELL: u8 = 2;
/// From any graveyard, not only its controller's.
pub const DIG_ANY: u8 = 4;
/// From the battlefield, for as long as it stays there: a trigger that
/// can come again, an ability with a cost, a standing permission. Not a
/// dig done once as the card enters.
pub const DIG_REPEATS: u8 = 8;

/// A cost reduction a card gives itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cheaper {
    #[default]
    No,
    /// By one for each instant and sorcery card (or the like) in its
    /// owner's graveyard.
    GraveyardSpells,
    /// Affinity for Forests.
    Forests,
    /// By the greatest mana value among Elementals its caster controls.
    BiggestElemental,
    /// Some other way: counted as two less.
    Somehow,
}

impl Profile {
    pub fn is(self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// Lets an instant or sorcery card of its controller's graveyard be
    /// cast again this turn, and does nothing else (Flashback).
    pub fn lends_flashback(self) -> bool {
        self.is(LENDS_FLASHBACK)
    }
}

thread_local! {
    static CARDS: RefCell<Vec<Option<Profile>>> = const { RefCell::new(Vec::new()) };
    static MODES: RefCell<HashMap<(u32, u32), Profile>> = RefCell::new(HashMap::new());
}

/// The profile of a card definition. Cached per thread by card reference:
/// a process works with one card pool.
pub fn of(pool: &CardPool, card: CardRef) -> Profile {
    CARDS.with(|c| {
        let mut c = c.borrow_mut();
        let i = card.0 as usize;
        if c.len() <= i {
            c.resize(i + 1, None);
        }
        if let Some(p) = c[i] {
            return p;
        }
        let p = build(pool.get(card));
        c[i] = Some(p);
        p
    })
}

/// The profile of one mode of a modal spell, from the mode's own text.
pub fn of_mode(card: CardRef, mode: usize, text: &str) -> Profile {
    of_text((card.0, u32::try_from(mode).unwrap_or(u32::MAX)), text)
}

/// The profile of an activated ability, from the ability's own text. An
/// ability id names one ability of the card pool, whichever object has it.
pub fn of_ability(ability: AbilityId, text: &str) -> Profile {
    of_text((u32::MAX, ability.0), text)
}

fn of_text(key: (u32, u32), text: &str) -> Profile {
    MODES.with(|m| {
        *m.borrow_mut().entry(key).or_insert_with(|| {
            let text = text.to_lowercase();
            let (flags, damage) = classify(&text);
            let pump = if flags & (PUMP | FIGHT) != 0 { pump_of(&text) } else { (0, 0) };
            Profile { flags, mv: 0, damage, pump, cheaper: Cheaper::No, engine: 0, mana: 0, again: 0, digs: 0, dig_cap: 0 }
        })
    })
}

fn build(def: &CardDef) -> Profile {
    let text = def.oracle_text.to_lowercase();
    let (mut flags, damage) = classify(&text);
    if def.is_land() {
        flags |= LAND;
        // A land's text is about making mana; only its type matters here.
        flags &= LAND | FAST;
        if text.contains("sacrifice this land: search your library for a basic land") {
            flags |= FETCH;
        }
    }
    if def.is_creature() {
        flags |= CREATURE;
    }
    if def.is_permanent_card() {
        flags |= PERMANENT;
    }
    if def.loyalty > 0 {
        flags |= PLANESWALKER;
    }
    if def.is_instant() || def.keywords.contains(Keyword::Flash) || text.lines().any(|l| l.trim() == "flash") {
        flags |= FAST;
    }
    if def.is_permanent_card() && !def.is_land() && text.lines().any(enters_line) {
        flags |= ENTERS;
    }
    if def.keywords.contains(Keyword::Prowess) {
        flags |= SPELL_PAYOFF;
    }
    if def.keywords.contains(Keyword::Haste) {
        flags |= HASTE;
    }
    if !def.is_land() && (text.contains("{t}: add") || text.contains("permanent you control: add") || text.contains("creature you control: add")) {
        flags |= MANA;
    }
    // A permanent that happens to say "draw" or "destroy" in a triggered
    // ability is still cast as a permanent; the roles below steer spells.
    let mv = u8::try_from(def.mana_cost.mana_value().min(20)).unwrap_or(20);
    let pump = if flags & (PUMP | FIGHT) != 0 { pump_of(&text) } else { (0, 0) };
    let engine = if def.is_permanent_card() && !def.is_land() { engine_of(&text) } else { 0 };
    let mana = if flags & MANA != 0 { mana_made(&text) } else { 0 };
    let (digs, dig_cap) = digs_of(&text);
    Profile { flags, mv, damage, pump, cheaper: cheaper_of(&text), engine, mana, again: again_of(&text, mv), digs, dig_cap }
}

/// What using a card with this (lowercase) text again from the graveyard
/// costs in mana, plus one; 0 when its text gives no such way. `mv` is the
/// card's own mana value, for the ways that cost what the card costs.
fn again_of(text: &str, mv: u8) -> u8 {
    for line in text.lines() {
        let line = line.trim();
        let keyword = ["flashback", "harmonize", "unearth", "disturb", "escape", "embalm", "eternalize", "encore"]
            .iter()
            .find_map(|k| line.strip_prefix(k))
            .filter(|rest| rest.trim_start().starts_with(['{', '—']));
        let cost = if let Some(rest) = keyword {
            // "flashback {2}{w} (you may cast ...)", "escape—{3}{b}{b}, exile four other cards".
            Some(mana_in(rest.split(['(', ',']).next().unwrap_or(rest)))
        } else if line == "jump-start" || line.starts_with("jump-start (") || line.starts_with("retrace") || line.starts_with("you may cast this card from your graveyard") {
            Some(usize::from(mv))
        } else {
            // "{3}{u}{u}, exile this card from your graveyard: draw two
            // cards.", "{3}{g}{g}: return this card and target land card
            // from your graveyard to the battlefield tapped."
            line.split_once(": ")
                .filter(|(cost, effect)| cost.contains("exile this card from your graveyard") || (effect.starts_with("return this card") && effect.contains("from your graveyard")))
                .map(|(cost, _)| mana_in(cost))
        };
        if let Some(c) = cost {
            return u8::try_from(c.min(20) + 1).unwrap_or(21);
        }
    }
    0
}

/// What a card with this (lowercase) text takes out of a graveyard to use
/// (`DIG_*`), and the most mana value it can take (0 for no limit it
/// states as a number). Cards taken as a cost or only counted are not
/// uses, nor is exiling a card with nothing done with it after; lands are
/// left out.
fn digs_of(text: &str) -> (u8, u8) {
    const USES: [&str; 11] =
        ["return", "onto the battlefield", "copy", "you may play", "you may cast", "cast any number of", "gains flashback", "gain flashback", "has flashback", "have flashback", "have sneak"];
    const STANDING: [&str; 5] = ["you may play", "you may cast", "has flashback", "have flashback", "have sneak"];
    // How a later sentence speaks of the card an earlier one took.
    const BACK: [&str; 10] = [" it ", " it.", " it,", "that card", "those cards", " them", "the cop", "exiled card", "chosen card", "this way"];
    const OWN: [&str; 2] = ["from your graveyard", "in your graveyard"];
    const ANYONE: [&str; 7] = ["in a graveyard", "from a graveyard", "from any graveyard", "opponent's graveyard", "player's graveyard", "from graveyards", "from all graveyards"];
    let mut out = 0u8;
    let mut cap = 0u8;
    for line in text.lines() {
        // Of an ability with a cost, its effect: what the cost takes out
        // of a graveyard is not a use. A colon inside an ability the line
        // gives away (in quotes) is not this ability's.
        let head = line.split('"').next().unwrap_or(line);
        let effect = head.find(": ").map_or(line, |at| &line[at + 2..]);
        // The card's own second use is not a dig; one it gives to other
        // cards (in quotes) is.
        if !effect.contains("graveyard") || !any(effect, &USES) || unquoted(effect).contains("this card from your graveyard") {
            continue;
        }
        // Without its ability word or chapter number: "raid — when this
        // creature enters, ...", "iii — return target creature card ...".
        let (mark, body) = effect.split_once(" — ").unwrap_or(("", effect));
        let chapter = !mark.is_empty() && mark.chars().all(|c| "iv, ".contains(c));
        let condition = body.split(", ").next().unwrap_or(body);
        let comes_again = any(condition, &["whenever ", "at the beginning of "]);
        let once = chapter || (body.starts_with("when ") && !comes_again);
        let sentences: Vec<&str> = effect.split(". ").collect();
        let mut kinds = 0u8;
        let mut limit: Option<Option<u8>> = None;
        for (i, raw) in sentences.iter().enumerate() {
            // Cards that are only counted, or that go back to the library,
            // are not taken to use.
            let sentence = uncounted(raw);
            let sentence = sentence.as_str();
            let anyone = any(sentence, &ANYONE);
            if !(anyone || any(sentence, &OWN)) || any(sentence, &["of your library", "of their library", "owner's library"]) {
                continue;
            }
            // Used in this sentence, or in a later one that speaks of
            // what this one took ("exile target creature card from a
            // graveyard. create a token that's a copy of it").
            let later = || sentences[i + 1..].iter().filter(|s| any(s, &BACK) || s.ends_with(" it"));
            if !any(sentence, &USES) && !later().any(|s| any(s, &USES)) {
                continue;
            }
            let all = any(sentence, &["nonland card", "cast spells from", "target card from your graveyard", "target cards from your graveyard"]);
            let mut found = 0u8;
            if all || names_card(sentence, "creature") || names_card(sentence, "permanent") || casts_spell(sentence, "creature") || casts_spell(sentence, "permanent") {
                found |= DIG_CREATURE;
            }
            if all || names_card(sentence, "instant") || names_card(sentence, "sorcery") || casts_spell(sentence, "sorcery") || any(sentence, &["noncreature card", "nonpermanent card"]) {
                found |= DIG_SPELL;
            }
            if found == 0 {
                continue;
            }
            if anyone {
                found |= DIG_ANY;
            }
            // From the battlefield for as long as it stays: a standing
            // permission ("you may cast creature spells from your
            // graveyard").
            if !once && any(sentence, &STANDING) {
                found |= DIG_REPEATS;
            }
            kinds |= found;
            // "with mana value 3 or less", "with total mana value 4 or
            // less", here or where a later sentence uses the cards. Of
            // several ways to dig, the widest limit stands.
            let here = std::iter::once(sentence).chain(later().copied()).find_map(|s| s.split("mana value ").skip(1).find_map(|rest| rest.split_once(" or less").and_then(|(n, _)| n.parse::<u8>().ok())));
            limit = Some(match (limit, here) {
                (None, n) => n,
                (Some(Some(a)), Some(b)) => Some(a.max(b)),
                _ => None,
            });
        }
        if kinds == 0 {
            continue;
        }
        // From the battlefield again: a trigger that can come more than
        // once, or an ability with a cost.
        if comes_again || head.contains(": ") {
            kinds |= DIG_REPEATS;
        }
        cap = match (out, limit.flatten()) {
            (0, Some(n)) => n,
            (_, Some(n)) if cap != 0 => cap.max(n),
            _ => 0,
        };
        out |= kinds;
    }
    (out, cap)
}

/// The sentence without the clauses that only count cards in a graveyard:
/// "if there are four or more permanent cards in your graveyard", "for
/// each creature card in your graveyard", "the number of creature cards
/// in your graveyard".
fn uncounted(sentence: &str) -> String {
    const ENDS: [&str; 4] = ["in your graveyard", "in a graveyard", "in all graveyards", "in their graveyard"];
    let mut out = sentence.to_string();
    for mark in ["for each", "the number of", "there are", "if you have"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(mark).map(|i| i + from) {
            // The clause runs to the first graveyard it names; it counts
            // when the cards are "in" that graveyard and nothing else is
            // said between.
            let clause = out[at..].find("graveyard").and_then(|g| {
                let rest = &out[at + g..];
                let len = g + if rest.starts_with("graveyards") { "graveyards".len() } else { "graveyard".len() };
                Some(len).filter(|len| {
                    let c = &out[at..at + len];
                    !c.contains(',') && c.contains("card") && ENDS.iter().any(|e| c.ends_with(e))
                })
            });
            match clause {
                Some(len) => out.replace_range(at..at + len, ""),
                None => from = at + mark.len(),
            }
        }
    }
    out
}

/// Whether the sentence lets spells of a type be cast out of a graveyard:
/// "you may cast a creature spell from your graveyard this turn", "cast a
/// permanent spell of each permanent type from your graveyard".
fn casts_spell(sentence: &str, kind: &str) -> bool {
    let spell = format!("{kind} spell");
    sentence.find(&spell).is_some_and(|at| {
        let rest = &sentence[at..];
        sentence[..at].contains("cast") && rest.find(" graveyard").is_some_and(|end| !rest[..end].contains(','))
    })
}

/// The line without what it puts in quotes (an ability it gives away).
fn unquoted(line: &str) -> String {
    line.split('"').step_by(2).collect()
}

/// Whether the line names cards of a type: the word (`kind`) in a list of
/// card types that ends in "card" ("creature or planeswalker card",
/// "equipment, instant, or sorcery card"), not a spell of that type or a
/// permanent ("whenever you cast an instant or sorcery spell", "activate
/// only as a sorcery").
fn names_card(line: &str, kind: &str) -> bool {
    const LIST: [&str; 21] = [
        "or", "and", "and/or", "artifact", "aura", "battle", "creature", "enchantment", "equipment", "food", "instant", "land", "legendary", "non-aura", "nonland", "permanent", "planeswalker", "saga",
        "sorcery", "spacecraft", "vehicle",
    ];
    line.match_indices(kind).any(|(at, _)| {
        if line[..at].chars().next_back().is_some_and(char::is_alphabetic) {
            // "noncreature", "nonpermanent".
            return false;
        }
        // One word the list does not know may stand in it: "instant,
        // sorcery, and/or tamiyo planeswalker cards".
        let mut unknown = 0;
        for word in line[at + kind.len()..].split([' ', ',']).filter(|w| !w.is_empty()) {
            if word == "card" || word == "cards" {
                return true;
            }
            if !LIST.contains(&word) {
                unknown += 1;
                if unknown > 1 || !word.chars().all(|c| c.is_alphabetic() || c == '-') || ["spell", "spells", "token", "tokens", "you", "that", "it"].contains(&word) {
                    return false;
                }
            }
        }
        false
    })
}

/// The most mana one use of a mana ability of a permanent with this
/// (lowercase) text nets: "{t}: add {r}{r}" is two, "add {g}, {w}, or {u}"
/// one, "{1}, {t}: add {g}{w}" one. An ability the card gives to other
/// permanents (in quotes) is not its own. Never less than one.
fn mana_made(text: &str) -> u8 {
    let mut best = 1usize;
    for line in text.lines() {
        let Some(at) = line.find(": add ") else { continue };
        if line[..at].matches('"').count() % 2 == 1 {
            continue;
        }
        let clause = line[at + 6..].split('.').next().unwrap_or("");
        let symbols = clause.split(" or ").flat_map(|part| part.split(", ")).map(|part| part.matches('{').count()).max().unwrap_or(0);
        let made = if symbols > 0 {
            symbols
        } else if clause.starts_with("two mana") {
            2
        } else if clause.starts_with("three mana") {
            3
        } else {
            1
        };
        let cost = line[..at].rsplit(". ").next().unwrap_or("");
        best = best.max(made.saturating_sub(mana_in(cost)));
    }
    u8::try_from(best.min(4)).unwrap_or(1)
}

/// The mana a (lowercase) cost asks for: "{1}, {t}" is one, "{2}{g}" three.
fn mana_in(cost: &str) -> usize {
    let mut paid = 0;
    let mut rest = cost;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else { break };
        paid += match &rest[open + 1..open + len] {
            "t" | "q" => 0,
            n if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => n.parse().unwrap_or(1),
            _ => 1,
        };
        rest = &rest[open + len + 1..];
    }
    paid
}

/// What a permanent's repeating abilities add to its worth, in tenths. A
/// line that triggers again and again ("whenever", "at the beginning of",
/// landfall) counts 3.5 points when it makes creatures bigger for good
/// (about the difference between a 0/1 and a 3/3), 1.5 when it pays in
/// cards, tokens, life or damage, and 0.7 otherwise or when it needs the
/// creature to connect or die first. A creature read by its size alone
/// looks harmless on the turn it should be killed: Sazh's Chocobo is a
/// 0/1.
fn engine_of(text: &str) -> u8 {
    let mut total = 0u32;
    for line in text.lines() {
        let line = line.trim();
        if line.contains("additional land on each of your turns") {
            total += 20;
            continue;
        }
        let repeats = any(line, &["whenever ", "at the beginning of ", "landfall"]) || line == "increment";
        if !repeats {
            continue;
        }
        let waits = any(line, &["deals combat damage to a player", " dies", "becomes the target"]);
        let grows = line == "increment" || (any(line, &["+1/+1 counter", "explores"]) && !line.contains("until end of turn"));
        let pays = any(line, &["draw", "create", "you gain", "loses", "return", "search your library", "damage", "double", "amass", "+1/+1"]);
        total += if waits {
            7
        } else if grows {
            35
        } else if pays {
            15
        } else {
            7
        };
    }
    u8::try_from(total.min(50)).unwrap_or(50)
}

/// What a sweeper's (lowercase) text does to each creature: the damage or
/// the toughness it takes off, or `None` when size doesn't matter (destroy
/// all, return all). A size the text leaves open counts as 3.
pub fn sweep_size(text: &str) -> Option<i32> {
    if let Some(at) = text.find("damage to each creature") {
        let before = &text[..at];
        let n = before.rfind("deals ").and_then(|d| number_after(&before[d..], "deals "));
        return Some(n.map_or(3, i32::from));
    }
    for key in ["creatures get -", "creature gets -"] {
        if text.contains(key) {
            return Some(number_after(text, key).map_or(3, i32::from));
        }
    }
    None
}

/// The creature type a sweeper's (lowercase) text spares: "return all
/// non-Elemental creatures" spares Elementals.
pub fn sweep_spares(text: &str) -> Option<&str> {
    let at = text.find("all non-")? + "all non-".len();
    let word = text[at..].split(|c: char| !c.is_ascii_alphabetic()).next()?;
    (!word.is_empty() && word != "land" && word != "creature").then_some(word)
}

fn cheaper_of(text: &str) -> Cheaper {
    if text.contains("affinity for forests") {
        return Cheaper::Forests;
    }
    let Some(line) = text.lines().find(|l| l.starts_with("this spell costs") && l.contains("less to cast")) else { return Cheaper::No };
    if line.contains("in your graveyard") && (line.contains("instant") || line.contains("noncreature")) {
        Cheaper::GraveyardSpells
    } else if line.contains("greatest mana value among elementals you control") {
        Cheaper::BiggestElemental
    } else {
        Cheaper::Somehow
    }
}

/// What a card costs `me` to cast right now, as a mana value: its printed
/// one less the reduction it gives itself (an estimate from the text; the
/// engine has the last word on what can be cast).
pub fn cost_now(state: &GameState, me: PlayerId, card: CardRef) -> u32 {
    let def = state.pool.get(card);
    let off = match of(&state.pool, card).cheaper {
        Cheaper::No => return def.mana_cost.mana_value(),
        Cheaper::GraveyardSpells => state.player(me).graveyard.iter().filter_map(|id| state.def_of(*id)).filter(|d| d.is_instant() || d.is_sorcery()).count(),
        Cheaper::Forests => state.permanents_of(me).filter(|id| state.pool.get(state.objects[*id].def).subtypes.iter().any(|t| t == "Forest")).count(),
        Cheaper::BiggestElemental => state
            .creatures_of(me)
            .map(|id| state.pool.get(state.objects[id].def))
            .filter(|d| d.subtypes.iter().any(|t| t == "Elemental"))
            .map(|d| d.mana_cost.mana_value() as usize)
            .max()
            .unwrap_or(0),
        Cheaper::Somehow => 2,
    };
    def.mana_cost.less_generic(u32::try_from(off).unwrap_or(u32::MAX)).mana_value()
}

/// What a card `me` holds or is about to hold will cost before long:
/// `cost_now`, except that a card made cheaper by the biggest Elemental
/// its caster controls also counts the Elementals in hand beside it, at
/// two mana short of one already in play. For the pilot's own cards only:
/// it reads the hand.
pub fn cost_soon(state: &GameState, me: PlayerId, card: CardRef) -> u32 {
    let now = cost_now(state, me, card);
    if of(&state.pool, card).cheaper != Cheaper::BiggestElemental {
        return now;
    }
    let held = state
        .player(me)
        .hand
        .iter()
        .filter_map(|id| state.objects.get(*id))
        .filter(|o| o.def != card && of(&state.pool, o.def).cheaper != Cheaper::BiggestElemental)
        .map(|o| state.pool.get(o.def))
        .filter(|d| d.is_creature() && d.subtypes.iter().any(|t| t == "Elemental"))
        .map(|d| d.mana_cost.mana_value())
        .max()
        .unwrap_or(0);
    now.min(state.pool.get(card).mana_cost.less_generic(held.saturating_sub(2)).mana_value())
}

/// The least a card can be played for from hand before long: its cost
/// (`cost_soon`), a cost its text offers instead (warp, evoke), or the
/// cost of its other face (an adventure, a split half).
pub fn least_cost(state: &GameState, me: PlayerId, card: CardRef) -> u32 {
    let def = state.pool.get(card);
    let mut least = cost_soon(state, me, card);
    let text = def.oracle_text.to_lowercase();
    for word in ["warp {", "evoke {"] {
        if let Some(at) = text.find(word).filter(|at| *at == 0 || text.as_bytes()[*at - 1] == b'\n') {
            let cost = text[at + word.len() - 1..].split(['\n', ' ', '(']).next().unwrap_or("");
            let value: u32 = cost.split('{').filter(|s| !s.is_empty()).map(|s| s.trim_end_matches('}').parse::<u32>().unwrap_or(1)).sum();
            least = least.min(value);
        }
    }
    for face in &def.faces {
        let f = state.pool.get(*face);
        if *face != card && !f.is_land() && f.mana_cost.mana_value() > 0 {
            least = least.min(f.mana_cost.mana_value());
        }
    }
    least
}

/// What a pump's text adds: "gets +3/+2" is (3, 2). An amount the text
/// leaves open ("+X/+0", "double the power") counts as a small one.
fn pump_of(text: &str) -> (i8, i8) {
    if let Some(at) = text.find("gets +") {
        let rest = &text[at + 6..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let power = digits.parse::<i8>().unwrap_or(2);
        let after = rest.get(digits.len().max(1)..).unwrap_or("");
        let toughness = after
            .strip_prefix("/+")
            .map_or(0, |r| r.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i8>().unwrap_or(0));
        return (power, toughness);
    }
    if text.contains("double the power of target") {
        return (3, 0);
    }
    if text.contains("base power and toughness 3/4") {
        return (2, 2);
    }
    if text.contains("+1/+1 counter") {
        return (1, 1);
    }
    (0, 0)
}

/// Whether a line of (lowercase) rules text counts lands or asks whether
/// one entered this turn, so that it does more with the land played.
fn counts_lands(line: &str) -> bool {
    any(line, &["lands you control", "land you control", "landfall", "land enter", "lands enter", "played a land", "more lands"])
}

/// Whether a line of (lowercase) rules text may hand its controller a card
/// to play: it draws, takes a card from the top of the library or out of
/// it into the hand, or lets a card be played from where it was put. Not
/// a line that counts lands, and not a draw that is only another
/// player's.
pub fn finds_line(line: &str) -> bool {
    if counts_lands(line) {
        return false;
    }
    let mut mine = line.to_string();
    for theirs in ["opponent draws", "opponents draw", "that player draws", "that player shuffles, then draws", "its controller draws", "its owner draws", "their controller draws", "their owner draws"] {
        mine = mine.replace(theirs, "");
    }
    mine.contains("draw")
        || (line.contains("into your hand") && any(line, &["look at the top", "search your library", "reveal the top"]))
        || any(line, &["you may play that card", "you may play those cards", "you may play it"])
}

/// Whether casting the card may find its controller a card to play this
/// turn (`finds_line`): anywhere in an instant or sorcery, and in an
/// ability that goes off as it enters for a permanent. An instant or
/// sorcery that counts lands anywhere is left out (Mysteries of the Deep
/// draws its third card only after the land); a permanent with landfall
/// is not, since it is better down before the land.
pub fn finds_cards(def: &CardDef) -> bool {
    let text = def.oracle_text.to_lowercase();
    let permanent = def.is_permanent_card();
    if !permanent && text.lines().any(counts_lands) {
        return false;
    }
    text.lines().any(|l| finds_line(l) && (!permanent || (l.starts_with("when ") && l.split(',').next().is_some_and(|head| head.ends_with(" enters")))))
}

/// Whether a (lowercase) line is a trigger of the card itself entering:
/// "when this creature enters, ...", "whenever this creature enters or
/// attacks, ...", also behind a name for the ability.
fn enters_line(line: &str) -> bool {
    let body = line.split_once(" — ").filter(|(_, rest)| rest.starts_with("when")).map_or(line, |(_, rest)| rest);
    let head = body.split(',').next().unwrap_or(body);
    let others = [" another ", " a ", " an ", " one or more ", " other "].iter().any(|w| head.contains(w));
    // "If you cast it", "if it was kicked": not for a card put there by an
    // effect.
    if any(body, &["if you cast", "was cast", "was kicked"]) {
        return false;
    }
    head.starts_with("when") && !others && (head.ends_with(" enters") || head.contains(" enters or "))
}

/// Cards drawn by a (lowercase) text that first discards the hand
/// ("discard your hand, then draw two cards"). `None` for other texts,
/// and where the text gives no number.
pub fn refill_of(text: &str) -> Option<usize> {
    let (_, after) = text.split_once("discard your hand")?;
    let word = after.split_once("draw ")?.1.split(' ').next()?;
    ["zero", "a", "two", "three", "four", "five", "six", "seven"].iter().position(|w| *w == word)
}

fn any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

/// The first number that follows `before` in `text` ("deals 3 damage").
fn number_after(text: &str, before: &str) -> Option<u8> {
    let at = text.find(before)? + before.len();
    let digits: String = text[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Whether a (lowercase) line exiles one of its controller's creatures
/// and returns it to the battlefield.
fn blinks(line: &str) -> bool {
    let taken = ["creature", "artifact or creature", "nonland permanent", "permanent"].iter().any(|what| {
        ["exile target ", "exile up to one target ", "exile another target ", "exile up to one other target "].iter().any(|how| line.contains(&format!("{how}{what} you control")))
    });
    taken && line.split_once(" you control").is_some_and(|(_, after)| after.contains("return") && after.contains("to the battlefield"))
}

/// Roles and damage from lowercase rules text.
fn classify(text: &str) -> (u32, u8) {
    let mut flags = 0u32;
    let mut damage = 0u8;
    if text.contains("counter target") && text.contains("spell") {
        flags |= COUNTER;
    }
    let graveyard_only = any(text, &["card from a graveyard", "card in your graveyard", "card from your graveyard"])
        && !any(text, &["destroy target", "damage to", "gets -", "exile target nonland", "exile target artifact, enchantment, or creature"]);
    if graveyard_only {
        flags |= GRAVEYARD;
    }
    if text.lines().any(|l| l.starts_with("target instant or sorcery card in your graveyard gains flashback")) {
        flags |= LENDS_FLASHBACK;
    }
    // "Exile target creature you control" is no removal: one of our own
    // comes back (Daydream), or pays for something.
    let away = text.replace("exile target creature you control", "").replace("exile target artifact or creature you control", "").replace("exile target nonland permanent you control", "");
    let edict = [
        "target opponent exiles a creature",
        "target opponent sacrifices a creature",
        "target opponent sacrifices a nontoken creature",
        "each opponent sacrifices a creature",
        "each opponent sacrifices a nontoken creature",
        "target player sacrifices a creature",
    ]
    .iter()
    .find_map(|how| text.split_once(how));
    if let Some((_, rest)) = edict {
        flags |= EDICT;
        if rest.split(['.', '\n']).next().is_some_and(|s| s.contains("with the greatest")) {
            flags |= EDICT_BEST;
        }
    }
    let hard = edict.is_some() || any(
        &away,
        &[
            "destroy target",
            "destroy up to one target",
            "exile target nonland",
            "exile target creature",
            "exile target artifact",
            "exile target permanent",
            "return target creature an opponent controls",
            "return target nonland permanent",
            "return target spell or permanent",
            "return up to one other target nonland permanent",
            "return up to one target artifact or creature",
        ],
    );
    let soft = any(
        text,
        &[
            "damage to target",
            "damage to any target",
            "damage to any other target",
            "damage to up to one target",
            "damage to each of one or two targets",
            "target creature gets -",
            "fights target",
            "fights up to one",
            "tap target creature an opponent",
            "tap up to one target creature",
            "tap up to two target creatures",
        ],
    );
    if (hard || soft) && !graveyard_only {
        flags |= REMOVAL;
        if hard {
            damage = 99;
        } else if let Some(n) = number_after(text, "deals ") {
            damage = n;
        } else if let Some(n) = number_after(text, "target creature gets -") {
            damage = n;
        }
    }
    if any(text, &["fights target", "fights up to one"]) && !hard {
        flags |= FIGHT;
    }
    if any(
        text,
        &[
            "destroy all",
            "exile all artifacts and creatures",
            "exile all attacking",
            "damage to each creature",
            "each creature with mana value",
            "airbend all other creatures",
            "return all non-",
            "other creatures get -",
            "destroy all artifacts and creatures",
        ],
    ) {
        flags |= SWEEPER;
    }
    if text.contains("draw")
        || (text.contains("into your hand") && any(text, &["look at the top", "search your library", "from your graveyard"]))
    {
        flags |= DRAW;
    }
    if any(
        text,
        &[
            "target creature you control gets +",
            "target creature gets +",
            "target creature gains trample and gets +",
            "double the power of target",
            "base power and toughness 3/4",
            "counters among any number of target creatures you control",
            "counter on each creature target player controls",
        ],
    ) {
        flags |= PUMP | OWN_TARGET;
    }
    if any(text, &["gains hexproof", "hexproof and indestructible", "and gains hexproof"]) && text.contains("target") {
        flags |= PROTECT | OWN_TARGET;
    }
    if any(text, &["discards that card", "that player exiles that card"]) {
        flags |= DISCARD;
    }
    if any(text, &["any target", "any other target", "damage to target opponent", "each opponent loses", "damage to each opponent", "target opponent loses"]) {
        flags |= BURN;
    }
    if any(text, &["whenever you cast a noncreature spell", "whenever you cast an instant or sorcery spell"]) {
        flags |= SPELL_PAYOFF;
    }
    if text.contains("permanent you control to its owner's hand") {
        flags |= SELF_BOUNCE | OWN_TARGET;
    }
    if text.lines().any(blinks) {
        flags |= BLINK | OWN_TARGET;
    }
    if text.contains("enchant creature you control") || (text.contains("target creature you control") && !any(text, &["you don't control", "an opponent controls", "any other target"])) {
        flags |= OWN_TARGET;
    }
    if text.contains("haste") {
        flags |= HASTE;
    }
    if text.contains("target creature you control deals damage equal to its power to any other target. then sacrifice it") {
        flags |= SAC_OWN;
    }
    if any(text, &["landfall", "whenever a land you control enters", "whenever a land enters the battlefield under your control"]) {
        flags |= LANDFALL;
    }
    (flags, damage)
}

/// The colours of mana a land can make, as a bit set in WUBRG order, from
/// its basic land types and its text.
pub fn land_colors(def: &CardDef) -> u8 {
    let mut out = 0u8;
    for (i, ty) in ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().enumerate() {
        if def.subtypes.iter().any(|s| s == ty) {
            out |= 1 << i;
        }
    }
    let text = def.oracle_text.to_lowercase();
    if text.contains("any color") || text.contains("choose a basic land type") {
        return 0b1_1111;
    }
    for line in text.lines().filter(|l| l.contains("add ")) {
        for (i, sym) in ["{w}", "{u}", "{b}", "{r}", "{g}"].iter().enumerate() {
            if line.contains(sym) {
                out |= 1 << i;
            }
        }
    }
    out
}

/// Colours a land makes only beside a land of certain basic types (the
/// Verge lands: "{T}: Add {U}. Activate only if you control an Island or
/// a Mountain."): those colours, and the land types that unlock them, as
/// bit sets in WUBRG order.
pub fn land_condition(def: &CardDef) -> (u8, u8) {
    let text = def.oracle_text.to_lowercase();
    let mut colors = 0u8;
    let mut types = 0u8;
    for line in text.lines().filter(|l| l.contains("add ") && l.contains("activate only if you control a")) {
        let (adds, rule) = line.split_once("activate only if").unwrap_or((line, ""));
        for (i, sym) in ["{w}", "{u}", "{b}", "{r}", "{g}"].iter().enumerate() {
            if adds.contains(sym) {
                colors |= 1 << i;
            }
        }
        for (i, ty) in ["plains", "island", "swamp", "mountain", "forest"].iter().enumerate() {
            if rule.contains(ty) {
                types |= 1 << i;
            }
        }
    }
    (colors, types)
}

/// The basic land types a land has (any of them, for one that chooses
/// its type as it enters), as a bit set in WUBRG order.
pub fn land_types(def: &CardDef) -> u8 {
    if def.oracle_text.to_lowercase().contains("choose a basic land type") {
        return 0b1_1111;
    }
    let mut out = 0u8;
    for (i, ty) in ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().enumerate() {
        if def.subtypes.iter().any(|s| s == ty) {
            out |= 1 << i;
        }
    }
    out
}

/// The colours a set of lands makes together: a conditional colour
/// counts once one of the lands has a type that unlocks it.
pub fn colors_together<'a>(lands: impl Iterator<Item = &'a CardDef> + Clone) -> u8 {
    colors_of_lands(lands.map(Land::read))
}

/// `colors_together` from lands already read.
pub fn colors_of_lands(lands: impl Iterator<Item = Land> + Clone) -> u8 {
    let types = lands.clone().fold(0u8, |t, l| t | l.types);
    lands.fold(0u8, |c, l| c | (l.colors & !l.cond) | if types & l.unlock != 0 { l.cond } else { 0 })
}

/// What the land rules read from a card's text, read once per card: the
/// policy asks for it at every land and colour check of every lookahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Land {
    /// `land_colors`.
    pub colors: u8,
    /// `land_condition`: colours made only beside a land type, and the
    /// types that unlock them.
    pub cond: u8,
    pub unlock: u8,
    /// `land_types`.
    pub types: u8,
    pub entry: Entry,
    /// "Sacrifice this land: search your library for a basic land", and
    /// whether it untaps that land once four or more lands are out.
    pub sac_for_basic: bool,
    pub sac_untaps_late: bool,
    /// Colours of the coloured mana symbols in its cost, as a WUBRG bit
    /// set (any card, not only lands).
    pub cost_colors: u8,
}

impl Land {
    pub fn read(def: &CardDef) -> Land {
        let (cond, unlock) = land_condition(def);
        let text = def.oracle_text.to_lowercase();
        let cost = format!("{}", def.mana_cost).to_lowercase();
        let mut cost_colors = 0u8;
        for (i, c) in ['w', 'u', 'b', 'r', 'g'].iter().enumerate() {
            if cost.contains(*c) {
                cost_colors |= 1 << i;
            }
        }
        Land {
            colors: land_colors(def),
            cond,
            unlock,
            types: land_types(def),
            entry: land_entry(def),
            sac_for_basic: text.contains("sacrifice this land: search your library for a basic land"),
            sac_untaps_late: text.contains("four or more lands, untap that land"),
            cost_colors,
        }
    }
}

thread_local! {
    static LANDS: RefCell<Vec<Option<Land>>> = const { RefCell::new(Vec::new()) };
}

/// `Land::read` of a card, cached per thread by card reference like `of`.
pub fn land(pool: &CardPool, card: CardRef) -> Land {
    LANDS.with(|c| {
        let mut c = c.borrow_mut();
        let i = card.0 as usize;
        if c.len() <= i {
            c.resize(i + 1, None);
        }
        if let Some(l) = c[i] {
            return l;
        }
        let l = Land::read(pool.get(card));
        c[i] = Some(l);
        l
    })
}

/// How a land enters, from its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Untapped,
    Tapped,
    /// Untapped for 2 life (shock lands).
    PayLife,
    /// Untapped with at most two other lands (fast lands).
    FewLands,
    /// Untapped with two or more other lands (slow lands).
    ManyLands,
    /// Untapped beside a basic land.
    WithBasic,
    /// Untapped beside a land of one of two basic types (bit set, WUBRG).
    WithType(u8),
    /// Untapped on its controller's first three turns.
    EarlyTurns,
}

pub fn land_entry(def: &CardDef) -> Entry {
    let text = def.oracle_text.to_lowercase();
    if text.contains("you may pay 2 life. if you don't, it enters tapped") {
        return Entry::PayLife;
    }
    if text.contains("enters tapped unless you control two or fewer other lands") {
        return Entry::FewLands;
    }
    if text.contains("enters tapped unless you control two or more other lands") {
        return Entry::ManyLands;
    }
    if text.contains("enters tapped unless you control a basic land") {
        return Entry::WithBasic;
    }
    if text.contains("enters tapped unless it's your first, second, or third turn") {
        return Entry::EarlyTurns;
    }
    if let Some(at) = text.find("enters tapped unless you control a") {
        let rest = &text[at..];
        let line = rest.lines().next().unwrap_or(rest);
        let mut types = 0u8;
        for (i, ty) in ["plains", "island", "swamp", "mountain", "forest"].iter().enumerate() {
            if line.contains(ty) {
                types |= 1 << i;
            }
        }
        if types != 0 {
            return Entry::WithType(types);
        }
        return Entry::Tapped;
    }
    if text.contains("this land enters tapped") || text.contains("if you don't, this land enters tapped") {
        return Entry::Tapped;
    }
    Entry::Untapped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_that_may_find_a_card_to_play() {
        let pool = antikythera_dsl::builtin_pool();
        let finds = |name: &str| finds_cards(pool.get(pool.lookup(name).unwrap_or_else(|| panic!("{name} is a card"))));
        // A look at the top, a draw, a search for a card to hand.
        for name in ["Stock Up", "Opt", "Sleight of Hand", "Bushwhack", "Winternight Stories"] {
            assert!(finds(name), "{name}");
        }
        // A permanent that does it as it enters, and one whose milled
        // card may be played.
        for name in ["Quantum Riddler", "Steamcore Scholar", "Tablet of Discovery"] {
            assert!(finds(name), "{name}");
        }
        // Counts lands, so the land first; a search that puts the land
        // onto the battlefield; a draw that is no part of entering.
        for name in ["Consult the Star Charts", "Lumbering Worldwagon", "Mightform Harmonizer", "Day of Judgment", "Kaito, Bane of Nightmares"] {
            assert!(!finds(name), "{name}");
        }
        // A spell that asks whether a land entered wants the land first,
        // wherever in its text it asks. A permanent with landfall does not.
        for name in ["Mysteries of the Deep", "Flow of Ideas", "Tragic Lesson"] {
            assert!(!finds(name), "{name}");
        }
        assert!(finds("Boughside Wanderers"));
        // Another player's draw finds nothing; one's own beside it does.
        for name in ["Deadly Cover-Up", "Call to Heel", "Baleful Mastery"] {
            assert!(!finds(name), "{name}");
        }
        assert!(finds("Dream Fracture") && finds("Together as One"));
        assert!(finds_line("{3}{r}, {t}: exile the top card of your library. until the end of your next turn, you may play that card."));
        assert!(!finds_line("look at the top x cards of your library, where x is the number of lands you control. put one of those cards into your hand."));
    }

    #[test]
    fn engines_from_text() {
        // Sazh's Chocobo, Mossborn Hydra: they grow.
        assert_eq!(engine_of("landfall — whenever a land you control enters, put a +1/+1 counter on this creature."), 35);
        assert_eq!(engine_of("trample\nthis creature enters with a +1/+1 counter on it.\nlandfall — whenever a land you control enters, double the number of +1/+1 counters on this creature."), 35);
        // Pays in life, cards or damage.
        assert_eq!(engine_of("whenever another creature you control enters, you gain 1 life."), 15);
        // Needs to connect first; a one-shot is no engine.
        assert_eq!(engine_of("trample\nwhenever this creature deals combat damage to a player, create a treasure token."), 7);
        assert_eq!(engine_of("flying\nwhen this creature enters, draw a card."), 0);
        // Icetill Explorer: the extra land drop and a landfall trigger.
        assert_eq!(engine_of("you may play an additional land on each of your turns.\nyou may play lands from your graveyard.\nlandfall — whenever a land you control enters, mill a card."), 27);
    }

    #[test]
    fn sweeper_sizes_from_text() {
        assert_eq!(sweep_size("fire — fire magic deals 1 damage to each creature"), Some(1));
        assert_eq!(sweep_size("draw two cards. then you may discard two cards. when you do, ill-timed explosion deals x damage to each creature, where x is the greatest mana value among cards discarded this way."), Some(3));
        assert_eq!(sweep_size("destroy all creatures."), None);
        assert_eq!(sweep_spares("when this creature enters, if you cast it, return all non-elemental creatures to their owners' hands."), Some("elemental"));
        assert_eq!(sweep_spares("destroy all creatures."), None);
    }

    #[test]
    fn cost_reductions_from_text() {
        assert_eq!(cheaper_of("flash\nthis spell costs {1} less to cast for each instant and sorcery card in your graveyard."), Cheaper::GraveyardSpells);
        assert_eq!(cheaper_of("this spell costs {x} less to cast, where x is the greatest mana value among elementals you control.\nflying"), Cheaper::BiggestElemental);
        assert_eq!(cheaper_of("affinity for forests\nlandfall — whenever a land you control enters, create a 3/4 green treefolk creature token with reach."), Cheaper::Forests);
        assert_eq!(cheaper_of("this spell costs {2} less to cast if you control a wizard."), Cheaper::Somehow);
        assert_eq!(cheaper_of("flying"), Cheaper::No);
    }

    #[test]
    fn a_verge_needs_its_land_type() {
        let pool = antikythera_dsl::builtin_pool();
        let get = |name: &str| pool.get(pool.lookup(name).expect("card in pool"));
        let (verge, island, canal) = (get("Riverpyre Verge"), get("Island"), get("Spirebluff Canal"));
        let both = land_colors(island) | land_colors(get("Mountain"));
        // Which of blue and red a Verge makes on its own is its unconditional colour only.
        let alone = colors_together([verge].into_iter());
        assert_eq!(alone.count_ones(), 1);
        assert_eq!(colors_together([verge, verge].into_iter()), alone);
        assert_eq!(colors_together([verge, canal].into_iter()), both);
        assert_eq!(colors_together([verge, island].into_iter()), both);
        assert_eq!(colors_together([verge, get("Steam Vents")].into_iter()), both);
    }

    #[test]
    fn roles_from_text() {
        let (f, d) = classify("counter target spell unless its controller pays {3}.");
        assert!(f & COUNTER != 0 && f & REMOVAL == 0 && d == 0);
        let (f, d) = classify("sear deals 4 damage to target creature or planeswalker.");
        assert!(f & REMOVAL != 0 && d == 4);
        let (f, d) = classify("destroy target creature or planeswalker.");
        assert!(f & REMOVAL != 0 && d == 99);
        let (f, _) = classify("target instant or sorcery card in your graveyard gains flashback until end of turn.");
        assert!(f & GRAVEYARD != 0 && f & REMOVAL == 0);
        let (f, _) = classify("destroy all creatures.");
        assert!(f & SWEEPER != 0);
        let (f, _) = classify("target creature you control gets +3/+2 until end of turn.");
        assert!(f & PUMP != 0 && f & OWN_TARGET != 0);
        let (f, d) = classify("target creature gets -2/-2 until end of turn.");
        assert!(f & REMOVAL != 0 && d == 2);
        let (f, _) = classify("counter up to one target activated or triggered ability.");
        assert!(f & COUNTER == 0);
        let (f, _) = classify("target creature you control deals damage equal to its power to any other target. then sacrifice it.");
        assert!(f & SAC_OWN != 0);
        let (f, _) = classify("landfall — whenever a land you control enters, put a +1/+1 counter on this creature.");
        assert!(f & LANDFALL != 0);
    }

    /// Texts that name one of our own creatures, or leave the choice to the
    /// opponent, are not aimed like "destroy target creature".
    #[test]
    fn own_creatures_and_edicts_from_text() {
        for (text, own) in [
            ("exile target creature you control, then return that card to the battlefield under its owner's control with a +1/+1 counter on it.", true),
            ("when this creature enters, exile up to one other target creature you control. return that card to the battlefield under its owner's control at the beginning of the next end step.", true),
            ("exile target creature. return that card to the battlefield under its owner's control at the beginning of the next end step.", false),
            ("exile target creature an opponent controls until this creature leaves the battlefield.", false),
        ] {
            let (f, _) = classify(text);
            assert_eq!((f & BLINK != 0, f & REMOVAL != 0), (own, !own), "{text}");
        }
        // Both at once: one mode of each.
        let (f, _) = classify("choose one or both —\n• exile target creature you don't control.\n• exile target creature you control, then return it to the battlefield under its owner's control.");
        assert!(f & BLINK != 0 && f & REMOVAL != 0);
        let (f, d) = classify("each opponent sacrifices a creature with the greatest mana value among creatures they control.");
        assert!(f & (EDICT | EDICT_BEST | REMOVAL) == EDICT | EDICT_BEST | REMOVAL && d == 99);
        // A payment is no edict, nor is what a sacrifice sets off.
        assert_eq!(classify("sacrifice a creature: draw a card.").0 & EDICT, 0);
        assert_eq!(classify("whenever an opponent sacrifices a creature, you gain 1 life.").0 & EDICT, 0);
        assert!(enters_line("when this creature enters, draw a card."));
        assert!(enters_line("wasp's sting — when the wondrous wasp enters, tap up to one target creature."));
        assert!(enters_line("whenever this creature enters or attacks, mill four cards."));
        assert!(!enters_line("when sunderflock enters, if you cast it, return all non-elemental creatures to their owners' hands."));
        assert!(!enters_line("whenever another creature you control enters, you gain 1 life."));
        assert!(!enters_line("landfall — whenever a land you control enters, draw a card."));
        assert_eq!(refill_of("discard your hand, then draw two cards."), Some(2));
        assert_eq!(refill_of("draw two cards."), None);
    }

    #[test]
    fn graveyard_uses_from_text() {
        // The card's own second use, and what it costs.
        assert_eq!(again_of("put a +1/+1 counter on each creature target player controls.\nflashback {1}{w}", 3), 3);
        assert_eq!(again_of("draw three cards. then discard two cards unless you discard a creature card.\nharmonize {4}{u} (you may cast this card from your graveyard for its harmonize cost.)", 3), 6);
        assert_eq!(again_of("when this creature enters, draw two cards, then discard two cards.\n{3}{u}{u}, exile this card from your graveyard: draw two cards.", 3), 6);
        assert_eq!(again_of("escape—{3}{b}{b}, exile four other cards from your graveyard.", 2), 6);
        assert_eq!(again_of("jump-start", 2), 3);
        assert_eq!(again_of("{3}{g}{g}: return this card and target land card from your graveyard to the battlefield tapped.", 3), 6);
        // What a card grants to others (in quotes) is not its own.
        assert_eq!(again_of("solved — sacrifice this case: creature cards in your graveyard gain \"you may cast this card from your graveyard\" until end of turn.", 1), 0);
        // Another card's flashback, a land named Escape Tunnel, a cost counted in the graveyard.
        assert_eq!(again_of("target instant or sorcery card in your graveyard gains flashback until end of turn. the flashback cost is equal to its mana cost.", 1), 0);
        assert_eq!(again_of("{t}, sacrifice this land: search your library for a basic land card, put it onto the battlefield tapped, then shuffle.", 0), 0);
        assert_eq!(again_of("this spell costs {1} less to cast for each instant and sorcery card in your graveyard.", 7), 0);

        // What a card digs up.
        assert_eq!(digs_of("mind swap — you may have superior spider-man enter as a copy of any creature card in a graveyard, except his name is superior spider-man. when you do, exile that card."), (DIG_CREATURE | DIG_ANY, 0));
        assert_eq!(digs_of("whenever this permanent enters or attacks, mill four cards, then you may return a non-avatar creature card or a planeswalker card from your graveyard to your hand."), (DIG_CREATURE | DIG_REPEATS, 0));
        assert_eq!(digs_of("when uldaros theorix enters, if you cast him, exile up to one target nonland card of each card type from your graveyard. copy those cards."), (DIG_CREATURE | DIG_SPELL, 0));
        assert_eq!(digs_of("target instant or sorcery card in your graveyard gains flashback until end of turn."), (DIG_SPELL, 0));
        assert_eq!(digs_of("when thor enters, exile target equipment, instant, or sorcery card from your graveyard. until the end of your next turn, you may play that card."), (DIG_SPELL, 0));
        // Graveyard hate, a cost, a count, a land, the card's own second use.
        assert_eq!(digs_of("{t}: exile target card from a graveyard."), (0, 0));
        assert_eq!(digs_of("{1}{b}, {t}, exile a creature card from your graveyard: create a 1/1 white spirit creature token."), (0, 0));
        assert_eq!(digs_of("this spell costs {1} less to cast for each instant and sorcery card in your graveyard."), (0, 0));
        assert_eq!(digs_of("whenever this creature deals combat damage to a player, return target land card from your graveyard to the battlefield tapped."), (0, 0));
        assert_eq!(digs_of("{3}{u}{u}, exile this card from your graveyard: draw two cards."), (0, 0));
        assert_eq!(digs_of("harmonize {4}{u} (you may cast this card from your graveyard for its harmonize cost.)"), (0, 0));
        // A second use the card gives to others (in quotes) is a dig; a
        // colon inside a token's quoted ability is not this card's cost.
        assert_eq!(digs_of("solved — sacrifice this case: creature cards in your graveyard gain \"you may cast this card from your graveyard\" until end of turn."), (DIG_CREATURE | DIG_REPEATS, 0));
        assert_eq!(
            digs_of("return up to one target creature card from your graveyard to your hand. create a 1/1 red mercenary creature token with \"{t}: target creature you control gets +1/+0 until end of turn. activate only as a sorcery.\""),
            (DIG_CREATURE, 0)
        );
        // Sorcery speed and a spell trigger are not instant or sorcery cards.
        assert_eq!(digs_of("{2}{b}, {t}, exile a creature you control: return target creature card from your graveyard to the battlefield. activate only as a sorcery."), (DIG_CREATURE | DIG_REPEATS, 0));
        assert_eq!(digs_of("repartee — whenever you cast an instant or sorcery spell that targets a creature, return target creature card from your graveyard to the battlefield."), (DIG_CREATURE | DIG_REPEATS, 0));
        // A cost that takes cards out of the graveyard, with an effect that digs.
        assert_eq!(digs_of("{2}{b}{b}, {t}, exile two cards from your graveyard: return target creature card from your graveyard to your hand."), (DIG_CREATURE | DIG_REPEATS, 0));
        // Cards only counted, and a card found in the library.
        assert_eq!(digs_of("descend 4 — when this creature enters, if there are four or more permanent cards in your graveyard, return up to one target nonland permanent other than this creature to its owner's hand."), (0, 0));
        assert_eq!(digs_of("descend 4 — when this creature enters, if there are four or more permanent cards in your graveyard, return target permanent card from your graveyard to your hand."), (DIG_CREATURE, 0));
        assert_eq!(digs_of("draw two cards. then you may exile this spell and four cards named sphinx's approach from your graveyard. if you do, search your library for a sphinx creature card, put it onto the battlefield, then shuffle."), (0, 0));
        assert_eq!(digs_of("when this land enters, you may put target creature card from your graveyard on top of your library."), (0, 0));
        // Lists of card types, standing permissions, another player's graveyard.
        assert_eq!(digs_of("when this spacecraft enters, mill three cards, then return a creature or spacecraft card from your graveyard to your hand."), (DIG_CREATURE, 0));
        assert_eq!(digs_of("during your turn, each non-lesson instant and sorcery card in your graveyard has flashback. the flashback cost is equal to that card's mana cost."), (DIG_SPELL | DIG_REPEATS, 0));
        assert_eq!(digs_of("during your turn, you may cast creature spells with power or toughness 1 or less from your graveyard. if you cast a spell this way, that creature enters with a finality counter on it."), (DIG_CREATURE | DIG_REPEATS, 0));
        assert_eq!(digs_of("during each of your turns, you may play a land and cast a permanent spell of each permanent type from your graveyard."), (DIG_CREATURE | DIG_REPEATS, 0));
        assert_eq!(digs_of("when this creature enters, exile target instant or sorcery card from an opponent's graveyard. you may cast it this turn, and mana of any type can be spent to cast that spell."), (DIG_SPELL | DIG_ANY, 0));
        assert_eq!(digs_of("return target card from your graveyard to your hand."), (DIG_CREATURE | DIG_SPELL, 0));
        assert_eq!(digs_of("put all creature cards from all graveyards onto the battlefield under your control."), (DIG_CREATURE | DIG_ANY, 0));
        // Each sentence by its own graveyard and its own use: a card only
        // exiled from the other side's is not taken, and one returned
        // from the controller's own does not reach the other side's.
        assert_eq!(digs_of("exile target creature card from an opponent's graveyard. return target creature you control to its owner's hand."), (0, 0));
        assert_eq!(digs_of("when this creature enters, you may put a card an opponent owns from exile into that player's graveyard. if you do, return target instant or sorcery card from your graveyard to your hand."), (DIG_SPELL, 0));
        // Taken in one sentence and used in a later one that speaks of it.
        assert_eq!(digs_of("when this creature enters, exile target creature card with mana value 3 or less from your graveyard. create a token that's a copy of it."), (DIG_CREATURE, 3));
        assert_eq!(digs_of("{2}{u}{b}: exile target creature card from a graveyard. create a token that's a copy of it, except it's a 4/4 black zombie."), (DIG_CREATURE | DIG_ANY | DIG_REPEATS, 0));
        // Done once on entering, whatever comes at a later step or under
        // an ability word; a saga's chapter comes once too.
        assert_eq!(digs_of("when this creature enters, return target creature card from your graveyard to the battlefield. sacrifice it at the beginning of the next end step."), (DIG_CREATURE, 0));
        assert_eq!(digs_of("raid — when this creature enters, if you attacked this turn, you may cast target instant or sorcery card from your graveyard this turn."), (DIG_SPELL, 0));
        assert_eq!(digs_of("iii — you may cast target creature card from your graveyard."), (DIG_CREATURE, 0));
        // A count beside a take, and a count of something else.
        assert_eq!(digs_of("you gain life equal to the number of creatures you control and return target creature card from your graveyard to your hand."), (DIG_CREATURE, 0));
        // A limit in mana value, where the text gives a number: of the
        // cards taken, not of something else the line names.
        assert_eq!(digs_of("destroy target creature with mana value 3 or less. then return target creature card from your graveyard to your hand."), (DIG_CREATURE, 0));
        assert_eq!(digs_of("+ {2} — return up to two creature cards with total mana value 4 or less from your graveyard to the battlefield."), (DIG_CREATURE, 4));
        assert_eq!(
            digs_of("infusion — at the beginning of your end step, if you gained life this turn, return up to one target creature card with mana value x or less from your graveyard to the battlefield, where x is the amount of life you gained this turn."),
            (DIG_CREATURE | DIG_REPEATS, 0)
        );
    }

    #[test]
    fn mana_made_by_one_tap() {
        assert_eq!(mana_made("{t}: add {g}."), 1);
        assert_eq!(mana_made("{t}: add {g} or {w}."), 1);
        assert_eq!(mana_made("when this artifact enters, mill a card.\n{t}: add {r}.\n{t}: add {r}{r}. spend this mana only to cast instant and sorcery spells."), 2);
        assert_eq!(mana_made("{t}: add two mana of any one color."), 2);
        // Three colours to choose from are still one mana; a cost in mana comes off.
        assert_eq!(mana_made("{t}: add {g}, {w}, or {u}."), 1);
        assert_eq!(mana_made("{1}, {t}: add {g}{w}."), 1);
        assert_eq!(mana_made("{t}: add {c}{c}."), 2);
        assert_eq!(mana_in("{2}{g}, {t}"), 3);
        // An ability given to other permanents is not the card's own.
        assert_eq!(mana_made("creatures you control have \"{t}: add {c}{c}.\""), 1);
        // A mana rock counts for what it makes, a card that makes none for nothing.
        let pool = antikythera_dsl::builtin_pool();
        let of_name = |name: &str| of(&pool, pool.lookup(name).expect("card in pool"));
        assert_eq!(of_name("Tablet of Discovery").mana, 2);
        assert_eq!(of_name("Llanowar Elves").mana, 1);
        assert_eq!(of_name("Haunted Screen").mana, 1);
        assert_eq!(of_name("Noble Hierarch").mana, 1);
        assert_eq!(of_name("Sol Ring").mana, 2);
        assert_eq!(of_name("Sapling Nursery").mana, 0);
    }

    #[test]
    fn pump_sizes() {
        assert_eq!(pump_of("target creature you control gets +3/+2 until end of turn."), (3, 2));
        assert_eq!(pump_of("target creature gains trample and gets +x/+0 until end of turn, where x is 1 plus"), (2, 0));
        assert_eq!(pump_of("target creature gets +3/+0 and gains haste until end of turn."), (3, 0));
        assert_eq!(pump_of("draw a card."), (0, 0));
    }
}
