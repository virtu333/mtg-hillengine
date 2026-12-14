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

#[derive(Clone, Copy, Debug, Default)]
pub struct Profile {
    pub flags: u32,
    pub mv: u8,
    /// What a targeted effect deals in damage or takes off toughness; 0
    /// when the text names no number, 99 when size doesn't matter (destroy,
    /// exile, return to hand).
    pub damage: u8,
    /// What a pump adds to power and toughness for the turn; (0, 0) when
    /// the card is no pump or the text gives no numbers.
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
}

/// Brings back, copies or recasts a creature card from a graveyard.
pub const DIG_CREATURE: u8 = 1;
/// Recasts an instant or sorcery card from its controller's graveyard.
pub const DIG_SPELL: u8 = 2;
/// From any graveyard, not only its controller's.
pub const DIG_ANY: u8 = 4;
/// Again and again while it is on the battlefield, not once on entering.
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
            let pump = if flags & PUMP != 0 { pump_of(&text) } else { (0, 0) };
            Profile { flags, mv: 0, damage, pump, cheaper: Cheaper::No, engine: 0, mana: 0, again: 0, digs: 0 }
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
    let pump = if flags & PUMP != 0 { pump_of(&text) } else { (0, 0) };
    let engine = if def.is_permanent_card() && !def.is_land() { engine_of(&text) } else { 0 };
    let mana = if flags & MANA != 0 { mana_made(&text) } else { 0 };
    Profile { flags, mv, damage, pump, cheaper: cheaper_of(&text), engine, mana, again: again_of(&text, mv), digs: digs_of(&text) }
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
/// (`DIG_*`). Cards taken as a cost or only counted are not uses, nor is
/// exiling an opponent's; lands are left out.
fn digs_of(text: &str) -> u8 {
    let mut out = 0u8;
    for line in text.lines() {
        let own = any(line, &["from your graveyard", "in your graveyard"]);
        let anyone = any(line, &["in a graveyard", "from a graveyard"]);
        if !own && !anyone {
            continue;
        }
        let used = any(line, &["return", "onto the battlefield", "copy", "you may play that card", "you may cast", "gains flashback"]);
        let paid = line.split_once(": ").is_some_and(|(cost, _)| cost.contains("graveyard"));
        if !used || paid || line.contains("this card from your graveyard") {
            continue;
        }
        let mut kinds = 0u8;
        if any(line, &["creature card", "nonland card", "permanent card"]) {
            kinds |= DIG_CREATURE;
        }
        if any(line, &["instant", "sorcery", "nonland card", "noncreature card"]) {
            kinds |= DIG_SPELL;
        }
        if kinds == 0 {
            continue;
        }
        if anyone {
            kinds |= DIG_ANY;
        }
        if any(line, &["whenever ", "at the beginning of "]) || line.contains(": ") {
            kinds |= DIG_REPEATS;
        }
        out |= kinds;
    }
    out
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

fn any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

/// The first number that follows `before` in `text` ("deals 3 damage").
fn number_after(text: &str, before: &str) -> Option<u8> {
    let at = text.find(before)? + before.len();
    let digits: String = text[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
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
    let hard = any(
        text,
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
            "target opponent exiles a creature",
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
    if any(text, &["permanent you control to its owner's hand", "exile target creature you control, then return"]) {
        flags |= SELF_BOUNCE | OWN_TARGET;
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
    let types = lands.clone().fold(0u8, |t, d| t | land_types(d));
    lands.fold(0u8, |c, d| {
        let (cond, unlock) = land_condition(d);
        c | (land_colors(d) & !cond) | if types & unlock != 0 { cond } else { 0 }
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
        assert_eq!(digs_of("mind swap — you may have superior spider-man enter as a copy of any creature card in a graveyard, except his name is superior spider-man. when you do, exile that card."), DIG_CREATURE | DIG_ANY);
        assert_eq!(digs_of("whenever this permanent enters or attacks, mill four cards, then you may return a non-avatar creature card or a planeswalker card from your graveyard to your hand."), DIG_CREATURE | DIG_REPEATS);
        assert_eq!(digs_of("when uldaros theorix enters, if you cast him, exile up to one target nonland card of each card type from your graveyard. copy those cards."), DIG_CREATURE | DIG_SPELL);
        assert_eq!(digs_of("target instant or sorcery card in your graveyard gains flashback until end of turn."), DIG_SPELL);
        assert_eq!(digs_of("when thor enters, exile target equipment, instant, or sorcery card from your graveyard. until the end of your next turn, you may play that card."), DIG_SPELL);
        // Graveyard hate, a cost, a count, a land, the card's own second use.
        assert_eq!(digs_of("{t}: exile target card from a graveyard."), 0);
        assert_eq!(digs_of("{1}{b}, {t}, exile a creature card from your graveyard: create a 1/1 white spirit creature token."), 0);
        assert_eq!(digs_of("this spell costs {1} less to cast for each instant and sorcery card in your graveyard."), 0);
        assert_eq!(digs_of("whenever this creature deals combat damage to a player, return target land card from your graveyard to the battlefield tapped."), 0);
        assert_eq!(digs_of("{3}{u}{u}, exile this card from your graveyard: draw two cards."), 0);
        assert_eq!(digs_of("harmonize {4}{u} (you may cast this card from your graveyard for its harmonize cost.)"), 0);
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
