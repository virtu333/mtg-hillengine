//! Deck validation: a deck against a format's rules, against a limited
//! card pool, and against the engine's card pool.
//!
//! Each check returns every problem it finds, not the first, and each
//! problem names the card and the numbers involved, so whoever built the
//! deck (a person or a model) can fix it in one pass.
//!
//! Not checked yet: a companion's deck-building condition (CR 702.139).
//! That belongs with declaring a companion, which the match layer will do.

use std::collections::HashMap;
use std::fmt;

use antikythera_core::card::{CardPool, CardRef};

use crate::deck::{Deck, Entry};
use crate::legality::{Format, LegalityTable, Status, normalize};

/// The cards a limited deck may add in any number (CR 100.2b and the
/// tournament rules: basic land cards are provided).
pub const FREE_BASICS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

/// Fewest cards in a limited main deck (CR 100.2b).
pub const LIMITED_MIN_MAIN: u32 = 40;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Problem {
    /// The main deck is smaller than the format's minimum.
    MainTooSmall { have: u32, min: u32 },
    /// The sideboard is larger than the format's maximum.
    SideboardTooLarge { have: u32, max: u32 },
    /// No card of this name is in the legality table: misspelled, or not
    /// legal in any format the table covers.
    UnknownCard { name: String },
    /// The card is not in the format's pool, or is banned in it.
    NotLegal {
        name: String,
        format: Format,
        banned: bool,
    },
    /// More copies, main deck and sideboard together, than allowed.
    TooManyCopies {
        name: String,
        have: u32,
        max: u32,
        /// The limit is one because the card is restricted in the format.
        restricted: bool,
    },
    /// A limited deck holds more copies than the player's card pool has.
    NotInPool {
        name: String,
        have: u32,
        available: u32,
    },
    /// The deck may be legal, but the engine has no definition of the card.
    NotImplemented { name: String },
}

impl Problem {
    /// Whether this is about what the engine can play, not about the
    /// format's rules.
    pub fn is_engine(&self) -> bool {
        matches!(self, Problem::NotImplemented { .. })
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::MainTooSmall { have, min } => {
                write!(
                    f,
                    "main deck has {have} cards; the minimum is {min} (add {})",
                    min - have
                )
            }
            Problem::SideboardTooLarge { have, max } => {
                write!(
                    f,
                    "sideboard has {have} cards; the maximum is {max} (remove {})",
                    have - max
                )
            }
            Problem::UnknownCard { name } => write!(
                f,
                "{name}: no such card in the legality table (misspelled, or not legal in any \
                 supported format)"
            ),
            Problem::NotLegal {
                name,
                format,
                banned: true,
            } => write!(f, "{name}: banned in {format}"),
            Problem::NotLegal {
                name,
                format,
                banned: false,
            } => write!(f, "{name}: not legal in {format}"),
            Problem::TooManyCopies {
                name,
                have,
                max,
                restricted,
            } => {
                write!(
                    f,
                    "{name}: {have} copies in main deck and sideboard together; the limit is {max}"
                )?;
                if *restricted {
                    write!(f, " (restricted)")?;
                }
                Ok(())
            }
            Problem::NotInPool {
                name,
                have,
                available: 0,
            } => write!(f, "{name}: {have} in the deck, none in your card pool"),
            Problem::NotInPool {
                name,
                have,
                available,
            } => write!(
                f,
                "{name}: {have} in the deck, only {available} in your card pool"
            ),
            Problem::NotImplemented { name } => {
                write!(f, "{name}: not implemented in the engine")
            }
        }
    }
}

/// Copies of each card in main deck and sideboard together, in the order
/// the deck first lists them. `canonical` gives the name a card is counted
/// under, so two spellings of one card are one card.
fn copies(deck: &Deck, canonical: impl Fn(&str) -> Option<String>) -> Vec<(String, u32, bool)> {
    let mut order: Vec<(String, u32, bool)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for e in deck.main.iter().chain(&deck.sideboard) {
        let (name, known) = match canonical(&e.name) {
            Some(n) => (n, true),
            None => (e.name.clone(), false),
        };
        let key = normalize(&name);
        if let Some(i) = index.get(&key) {
            order[*i].1 += e.count;
        } else {
            index.insert(key, order.len());
            order.push((name, e.count, known));
        }
    }
    order
}

/// Every way `deck` breaks the rules of a constructed `format`: deck and
/// sideboard size (CR 100.2a, 100.4a), the format's card pool and ban
/// list, and the copy limit. Empty means the deck is legal.
pub fn check_constructed(deck: &Deck, format: Format, table: &LegalityTable) -> Vec<Problem> {
    let mut problems = Vec::new();
    let main = deck.main_count();
    if main < format.min_main() {
        problems.push(Problem::MainTooSmall {
            have: main,
            min: format.min_main(),
        });
    }
    let side = deck.sideboard_count();
    if side > format.max_sideboard() {
        problems.push(Problem::SideboardTooLarge {
            have: side,
            max: format.max_sideboard(),
        });
    }
    for (name, have, known) in copies(deck, |n| table.get(n).map(|c| c.name.clone())) {
        if !known {
            problems.push(Problem::UnknownCard { name });
            continue;
        }
        let card = table.get(&name).expect("a canonical name is in the table");
        match card.status(format) {
            Status::NotLegal | Status::Banned => {
                problems.push(Problem::NotLegal {
                    name,
                    format,
                    banned: card.status(format) == Status::Banned,
                });
            }
            Status::Legal | Status::Restricted => {
                if let Some(max) = card.limit_in(format)
                    && have > max
                {
                    problems.push(Problem::TooManyCopies {
                        name,
                        have,
                        max,
                        restricted: card.status(format) == Status::Restricted,
                    });
                }
            }
        }
    }
    problems
}

/// Every way `deck` breaks the rules of a limited event, where `cards` is
/// what the player opened or drafted: at least 40 cards in the main deck,
/// and nothing beyond the pool but basic lands (CR 100.2b). There is no
/// copy limit and no sideboard limit; `table`, when given, only lets two
/// spellings of a name count as one card.
pub fn check_limited(deck: &Deck, cards: &[Entry], table: Option<&LegalityTable>) -> Vec<Problem> {
    let canonical = |n: &str| table.and_then(|t| t.get(n)).map(|c| c.name.clone());
    let mut available: HashMap<String, u32> = HashMap::new();
    for e in cards {
        let name = canonical(&e.name).unwrap_or_else(|| e.name.clone());
        *available.entry(normalize(&name)).or_default() += e.count;
    }
    let mut problems = Vec::new();
    let main = deck.main_count();
    if main < LIMITED_MIN_MAIN {
        problems.push(Problem::MainTooSmall {
            have: main,
            min: LIMITED_MIN_MAIN,
        });
    }
    for (name, have, _) in copies(deck, canonical) {
        let key = normalize(&name);
        if FREE_BASICS.iter().any(|b| normalize(b) == key) {
            continue;
        }
        let available = available.get(&key).copied().unwrap_or(0);
        if have > available {
            problems.push(Problem::NotInPool {
                name,
                have,
                available,
            });
        }
    }
    problems
}

/// The engine's definition of a card named `name`, if it has one that can
/// go in a deck. `table`, when given, turns any spelling into the card's
/// full name first.
fn find(pool: &CardPool, name: &str, table: Option<&LegalityTable>) -> Option<CardRef> {
    let full = table.and_then(|t| t.get(name)).map(|c| c.name.as_str());
    let r = full
        .and_then(|n| pool.lookup(n))
        .or_else(|| pool.lookup(name))?;
    let def = pool.get(r);
    // A token or an emblem has a definition and is no card; nor is one
    // face of a card (the name finds the whole card when it is spelled
    // out, and the table spells it out).
    let whole = pool.lookup(&def.name) == Some(r);
    (!def.token && !def.emblem && whole).then_some(r)
}

/// The cards of `deck` the engine has no definition of.
pub fn check_implemented(
    deck: &Deck,
    pool: &CardPool,
    table: Option<&LegalityTable>,
) -> Vec<Problem> {
    let canonical = |n: &str| table.and_then(|t| t.get(n)).map(|c| c.name.clone());
    copies(deck, canonical)
        .into_iter()
        .filter(|(name, _, _)| find(pool, name, table).is_none())
        .map(|(name, _, _)| Problem::NotImplemented { name })
        .collect()
}

/// A deck as the engine takes it: one `CardRef` a card.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ResolvedDeck {
    pub main: Vec<CardRef>,
    pub sideboard: Vec<CardRef>,
}

/// `deck` as engine cards, or the cards the engine doesn't have.
pub fn resolve(
    deck: &Deck,
    pool: &CardPool,
    table: Option<&LegalityTable>,
) -> Result<ResolvedDeck, Vec<Problem>> {
    let missing = check_implemented(deck, pool, table);
    if !missing.is_empty() {
        return Err(missing);
    }
    let cards = |list: &[Entry]| -> Vec<CardRef> {
        list.iter()
            .flat_map(|e| {
                let r = find(pool, &e.name, table).expect("checked above");
                std::iter::repeat_n(r, e.count as usize)
            })
            .collect()
    };
    Ok(ResolvedDeck {
        main: cards(&deck.main),
        sideboard: cards(&deck.sideboard),
    })
}
