//! The legality table: each card's status in each constructed format and
//! how many copies a deck may hold.
//!
//! Text form, one card a line, sorted by name, the fields separated by
//! tabs (shown here as spaces):
//!
//! ```text
//! # snapshot 2026-10-29T09:02:02.225+00:00
//! # formats standard pioneer modern legacy vintage pauper historic timeless
//! Black Lotus    ---BR---    4
//! Forest    LLLLLLLL    *
//! Seven Dwarves    -LLLL-LL    7
//! ```
//!
//! The status letters follow the `formats` line: `L` legal, `B` banned,
//! `R` restricted, `-` not legal. The last column is the number of copies
//! the card's own text allows (CR 100.2a): 4 unless the card says
//! otherwise, `*` for basic lands and "any number of cards named".
//! A restricted card is limited to one copy by its status, not here.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use thiserror::Error;

/// A constructed format with a card pool of its own.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Format {
    Standard,
    Pioneer,
    Modern,
    Legacy,
    Vintage,
    Pauper,
    Historic,
    Timeless,
}

impl Format {
    pub const ALL: [Format; 8] = [
        Format::Standard,
        Format::Pioneer,
        Format::Modern,
        Format::Legacy,
        Format::Vintage,
        Format::Pauper,
        Format::Historic,
        Format::Timeless,
    ];

    /// The format's name in Scryfall's `legalities` object and in the table.
    pub fn key(self) -> &'static str {
        match self {
            Format::Standard => "standard",
            Format::Pioneer => "pioneer",
            Format::Modern => "modern",
            Format::Legacy => "legacy",
            Format::Vintage => "vintage",
            Format::Pauper => "pauper",
            Format::Historic => "historic",
            Format::Timeless => "timeless",
        }
    }

    pub fn from_key(key: &str) -> Option<Format> {
        Format::ALL
            .into_iter()
            .find(|f| f.key().eq_ignore_ascii_case(key))
    }

    /// Fewest cards in the main deck (CR 100.2a).
    pub fn min_main(self) -> u32 {
        60
    }

    /// Most cards in the sideboard (CR 100.4a).
    pub fn max_sideboard(self) -> u32 {
        15
    }

    fn index(self) -> usize {
        self as usize
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Legal,
    NotLegal,
    Banned,
    /// Legal, one copy to a deck (Vintage).
    Restricted,
}

impl Status {
    /// Scryfall's word for the status.
    pub fn from_scryfall(s: &str) -> Status {
        match s {
            "legal" => Status::Legal,
            "banned" => Status::Banned,
            "restricted" => Status::Restricted,
            _ => Status::NotLegal,
        }
    }

    fn letter(self) -> char {
        match self {
            Status::Legal => 'L',
            Status::NotLegal => '-',
            Status::Banned => 'B',
            Status::Restricted => 'R',
        }
    }

    fn from_letter(c: char) -> Option<Status> {
        Some(match c {
            'L' => Status::Legal,
            '-' => Status::NotLegal,
            'B' => Status::Banned,
            'R' => Status::Restricted,
            _ => return None,
        })
    }
}

/// One card's row of the table.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CardLegality {
    /// The card's full name; both faces' names joined by ` // ` for a card
    /// with two.
    pub name: String,
    statuses: [Status; Format::ALL.len()],
    /// Copies the card's own text allows in a deck; `None` is any number.
    pub max_copies: Option<u32>,
}

impl CardLegality {
    pub fn new(name: impl Into<String>, max_copies: Option<u32>) -> Self {
        CardLegality {
            name: name.into(),
            statuses: [Status::NotLegal; Format::ALL.len()],
            max_copies,
        }
    }

    pub fn status(&self, format: Format) -> Status {
        self.statuses[format.index()]
    }

    pub fn set_status(&mut self, format: Format, status: Status) {
        self.statuses[format.index()] = status;
    }

    /// Whether a deck of the format may hold the card at all.
    pub fn playable_in(&self, format: Format) -> bool {
        matches!(self.status(format), Status::Legal | Status::Restricted)
    }

    /// Copies a deck of the format may hold, sideboard included; `None` is
    /// any number.
    pub fn limit_in(&self, format: Format) -> Option<u32> {
        match self.status(format) {
            Status::Restricted => Some(1),
            _ => self.max_copies,
        }
    }

    /// Whether the card has a status other than "not legal" somewhere.
    pub fn known_anywhere(&self) -> bool {
        self.statuses.iter().any(|s| *s != Status::NotLegal)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TableError {
    #[error("legality table has no `# formats` line before its first card")]
    NoFormats,
    #[error("legality table line {line}: {reason}")]
    Line { line: usize, reason: String },
}

/// Card legality for every card with a status in some constructed format.
#[derive(Clone, Debug, Default)]
pub struct LegalityTable {
    snapshot: String,
    cards: Vec<CardLegality>,
    /// Normalized full name, and the front face's name where no other card
    /// claims it, to an index into `cards`.
    by_name: HashMap<String, usize>,
}

/// A name as the table looks it up: lower case, common accented letters
/// folded to ASCII, and the separator of a two-faced name in one spelling,
/// so `Lim-Dul's Vault`, `fire / ice` and `Fire//Ice` all find their card.
pub fn normalize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for part in name.split('/').filter(|p| !p.trim().is_empty()) {
        if !out.is_empty() {
            out.push_str(" // ");
        }
        let mut gap = false;
        for c in part.trim().chars() {
            if c.is_whitespace() {
                gap = true;
                continue;
            }
            if gap {
                out.push(' ');
                gap = false;
            }
            match c {
                'á' | 'à' | 'â' | 'ä' | 'ã' | 'Á' | 'À' | 'Â' | 'Ä' => out.push('a'),
                'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => out.push('e'),
                'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Î' => out.push('i'),
                'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ô' | 'Ö' => out.push('o'),
                'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Û' | 'Ü' => out.push('u'),
                'ñ' | 'Ñ' => out.push('n'),
                'ç' | 'Ç' => out.push('c'),
                '’' | '‘' => out.push('\''),
                'Æ' | 'æ' => out.push_str("ae"),
                c => out.extend(c.to_lowercase()),
            }
        }
    }
    out
}

impl LegalityTable {
    /// The table committed with the engine (`data/formats/legality.tsv`).
    pub fn builtin() -> &'static LegalityTable {
        static TABLE: OnceLock<LegalityTable> = OnceLock::new();
        TABLE.get_or_init(|| {
            LegalityTable::parse(include_str!("../../../data/formats/legality.tsv"))
                .unwrap_or_else(|e| panic!("built-in legality table: {e}"))
        })
    }

    /// A table of `cards`, as of `snapshot` (any text naming the date).
    pub fn new(snapshot: impl Into<String>, mut cards: Vec<CardLegality>) -> Self {
        cards.sort_by(|a, b| a.name.cmp(&b.name));
        cards.dedup_by(|a, b| a.name == b.name);
        let mut by_name: HashMap<String, usize> = HashMap::with_capacity(cards.len());
        for (i, c) in cards.iter().enumerate() {
            by_name.insert(normalize(&c.name), i);
        }
        // A two-faced card answers to its front face's name as well, unless
        // that is another card's whole name or two cards share it.
        let mut fronts: HashMap<String, Option<usize>> = HashMap::new();
        for (i, c) in cards.iter().enumerate() {
            if let Some((front, _)) = c.name.split_once(" // ") {
                fronts
                    .entry(normalize(front))
                    .and_modify(|e| *e = None)
                    .or_insert(Some(i));
            }
        }
        for (front, i) in fronts {
            if let Some(i) = i {
                by_name.entry(front).or_insert(i);
            }
        }
        LegalityTable {
            snapshot: snapshot.into(),
            cards,
            by_name,
        }
    }

    pub fn parse(text: &str) -> Result<LegalityTable, TableError> {
        let mut snapshot = String::new();
        let mut columns: Option<Vec<Option<Format>>> = None;
        let mut cards = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let bad = |reason: String| TableError::Line {
                line: n + 1,
                reason,
            };
            if let Some(rest) = line.strip_prefix('#') {
                let rest = rest.trim();
                if let Some(s) = rest.strip_prefix("snapshot") {
                    snapshot = s.trim().to_string();
                } else if let Some(f) = rest.strip_prefix("formats") {
                    // A column this build doesn't know is carried, unread.
                    columns = Some(f.split_whitespace().map(Format::from_key).collect());
                }
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            let columns = columns.as_ref().ok_or(TableError::NoFormats)?;
            let mut fields = line.split('\t');
            let (Some(name), Some(letters), Some(limit), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(bad("expected name, statuses, copy limit".to_string()));
            };
            if letters.chars().count() != columns.len() {
                return Err(bad(format!(
                    "{} status letters for {} formats",
                    letters.chars().count(),
                    columns.len()
                )));
            }
            let max_copies = if limit == "*" {
                None
            } else {
                Some(
                    limit
                        .parse()
                        .map_err(|_| bad(format!("copy limit {limit:?}")))?,
                )
            };
            let mut card = CardLegality::new(name, max_copies);
            for (c, format) in letters.chars().zip(columns) {
                let status =
                    Status::from_letter(c).ok_or_else(|| bad(format!("status letter {c:?}")))?;
                if let Some(format) = format {
                    card.set_status(*format, status);
                }
            }
            cards.push(card);
        }
        Ok(LegalityTable::new(snapshot, cards))
    }

    /// The table's text form; `parse` reads it back.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        writeln!(out, "# snapshot {}", self.snapshot).unwrap();
        out.push_str("# formats");
        for f in Format::ALL {
            write!(out, " {}", f.key()).unwrap();
        }
        out.push('\n');
        for c in &self.cards {
            out.push_str(&c.name);
            out.push('\t');
            out.extend(c.statuses.iter().map(|s| s.letter()));
            match c.max_copies {
                Some(n) => writeln!(out, "\t{n}").unwrap(),
                None => out.push_str("\t*\n"),
            }
        }
        out
    }

    /// What the table was generated from.
    pub fn snapshot(&self) -> &str {
        &self.snapshot
    }

    /// A card by name, however the name is spelled (see [`normalize`]); a
    /// two-faced card by its full name or its front face's.
    pub fn get(&self, name: &str) -> Option<&CardLegality> {
        self.by_name.get(&normalize(name)).map(|i| &self.cards[*i])
    }

    /// Every card, by name.
    pub fn cards(&self) -> impl Iterator<Item = &CardLegality> {
        self.cards.iter()
    }

    /// The cards a deck of `format` may hold.
    pub fn playable(&self, format: Format) -> impl Iterator<Item = &CardLegality> {
        self.cards.iter().filter(move |c| c.playable_in(format))
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }
}
