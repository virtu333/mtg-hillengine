//! `legality`: the format legality table (`data/formats/legality.tsv`)
//! from the local snapshot. The table is committed, so deck validation
//! needs no snapshot; this regenerates it after an `ingest`.

use std::path::PathBuf;

use antikythera_formats::{CardLegality, Format, LegalityTable, Status};
use anyhow::{Result, bail};

use crate::DataDir;
use crate::scryfall::{Card, read_cards};

/// Where the committed table lives.
pub fn table_path(data: &DataDir) -> PathBuf {
    data.root().join("formats").join("legality.tsv")
}

const NUMBER_WORDS: [&str; 21] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
];

/// Copies of the card a deck may hold by the card's own text (CR 100.2a);
/// `None` is any number.
fn max_copies(card: &Card) -> Result<Option<u32>> {
    let front_type = card
        .type_line
        .as_deref()
        .or_else(|| card.card_faces.first().and_then(|f| f.type_line.as_deref()))
        .unwrap_or("");
    let front_type = front_type.split(" // ").next().unwrap_or("");
    let supertypes = front_type.split('—').next().unwrap_or("");
    let has = |word| supertypes.split_whitespace().any(|w| w == word);
    if has("Basic") && has("Land") {
        return Ok(None);
    }
    let texts = card.oracle_text.iter().chain(
        card.card_faces
            .iter()
            .filter_map(|f| f.oracle_text.as_ref()),
    );
    for text in texts {
        let Some(at) = text.find("A deck can have ") else {
            continue;
        };
        let rest = &text[at + "A deck can have ".len()..];
        if rest.starts_with("any number of cards named ") {
            return Ok(None);
        }
        if let Some(rest) = rest.strip_prefix("up to ") {
            let word = rest.split_whitespace().next().unwrap_or("");
            let n = NUMBER_WORDS
                .iter()
                .position(|w| *w == word)
                .or_else(|| word.parse().ok());
            if let Some(n) = n
                && rest[word.len()..].starts_with(" cards named ")
            {
                return Ok(Some(u32::try_from(n)?));
            }
        }
        bail!(
            "{}: a deck-size sentence this reader doesn't know: {text:?}",
            card.name
        );
    }
    Ok(Some(4))
}

/// The table for the snapshot in `data`, stamped `updated_at`.
pub fn build(data: &DataDir, updated_at: &str) -> Result<LegalityTable> {
    let mut cards = Vec::new();
    for card in read_cards(&data.scryfall_bulk("oracle_cards"))? {
        let card = card?;
        if card.object != "card" || card.oracle_id.is_none() {
            continue;
        }
        let mut row = CardLegality::new(card.name.clone(), None);
        for format in Format::ALL {
            let status = card
                .legalities
                .get(format.key())
                .map_or(Status::NotLegal, |s| Status::from_scryfall(s));
            row.set_status(format, status);
        }
        // Tokens, art cards, and cards of no constructed format.
        if !row.known_anywhere() {
            continue;
        }
        row.max_copies = max_copies(&card)?;
        cards.push(row);
    }
    let n = cards.len();
    let table = LegalityTable::new(updated_at, cards);
    if table.len() != n {
        bail!(
            "{} cards in the snapshot share a name with another",
            n - table.len()
        );
    }
    Ok(table)
}
