//! Deck lists, format legality, and deck validation.
//!
//! Two questions are kept apart throughout: whether a deck is legal in a
//! format (the format's card pool, ban list, and deck construction rules),
//! and whether the engine can play it (every card has a definition in the
//! engine's pool). A deck can be one without the other.
//!
//! Card legality comes from a table generated from the Scryfall snapshot
//! (`aky-cards legality`) and committed as `data/formats/legality.tsv`, so
//! nothing here needs the snapshot at run time. A table describes one date;
//! simulating an event of another date means loading another table.

pub mod check;
pub mod deck;
pub mod legality;

pub use check::{
    Problem, ResolvedDeck, check_constructed, check_implemented, check_limited, resolve,
};
pub use deck::{Deck, DeckParseError, Entry};
pub use legality::{CardLegality, Format, LegalityTable, Status, TableError, normalize};
