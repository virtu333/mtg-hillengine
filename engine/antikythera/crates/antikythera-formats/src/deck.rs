//! A deck list: a main deck and a sideboard, by card name.
//!
//! The text form is the one deck sites, Magic Online and Arena export:
//!
//! ```text
//! 4 Lightning Bolt
//! 20 Mountain
//!
//! Sideboard
//! 2 Smash to Smithereens
//! ```
//!
//! A line is a count and a name (`4 Lightning Bolt`, `4x Lightning Bolt`,
//! or a bare name for one copy). A `Sideboard` line starts the sideboard;
//! so does the first blank line after the main deck in a list with no
//! section names. `SB: 2 Name` puts one line in the sideboard. Arena's set
//! and collector number (`4 Opt (XLN) 65`) are dropped, as are `#` and
//! `//` comments. Arena's `Companion` section is skipped: it repeats a
//! card the sideboard already lists.

use std::fmt::Write as _;

use thiserror::Error;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: String,
    pub count: u32,
}

impl Entry {
    pub fn new(name: impl Into<String>, count: u32) -> Self {
        Entry {
            name: name.into(),
            count,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Deck {
    pub main: Vec<Entry>,
    pub sideboard: Vec<Entry>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DeckParseError {
    #[error("deck list line {line}: {reason}: {text:?}")]
    Line {
        line: usize,
        reason: &'static str,
        text: String,
    },
    #[error("deck list is empty")]
    Empty,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Main,
    Sideboard,
    /// A section whose cards are not part of the deck's count.
    Skipped,
}

fn section_header(line: &str) -> Option<Section> {
    let word = line.trim_end_matches(':').trim();
    // "Sideboard (15)" and the like.
    let word = word.split('(').next().unwrap_or(word).trim();
    match word.to_ascii_lowercase().as_str() {
        "deck" | "main" | "maindeck" | "main deck" | "mainboard" => Some(Section::Main),
        "sideboard" | "side" | "sb" => Some(Section::Sideboard),
        "companion" | "about" | "maybeboard" => Some(Section::Skipped),
        _ => None,
    }
}

/// `name` without Arena's trailing set code and collector number.
fn strip_printing(name: &str) -> &str {
    let Some(open) = name.rfind(" (") else {
        return name;
    };
    let rest = &name[open + 2..];
    let Some((set, number)) = rest.split_once(')') else {
        return name;
    };
    let set_ok = (2..=6).contains(&set.len()) && set.chars().all(|c| c.is_ascii_alphanumeric());
    let number_ok = number
        .trim()
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '★');
    if set_ok && number_ok {
        name[..open].trim_end()
    } else {
        name
    }
}

impl Deck {
    pub fn parse(text: &str) -> Result<Deck, DeckParseError> {
        let mut deck = Deck::default();
        let mut section = Section::Main;
        let mut named_sections = false;
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                // With no section names, a gap after the main deck is the
                // only mark of the sideboard.
                if !named_sections && section == Section::Main && !deck.main.is_empty() {
                    section = Section::Sideboard;
                }
                continue;
            }
            if line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            if let Some(s) = section_header(line) {
                section = s;
                named_sections = true;
                continue;
            }
            let (line, target) = match line
                .strip_prefix("SB:")
                .or_else(|| line.strip_prefix("sb:"))
            {
                Some(rest) => (rest.trim(), Section::Sideboard),
                None => (line, section),
            };
            let bad = |reason| DeckParseError::Line {
                line: n + 1,
                reason,
                text: raw.to_string(),
            };
            let (count, name) = match line.split_once(char::is_whitespace) {
                Some((first, rest)) => {
                    let digits = first.strip_suffix(['x', 'X']).unwrap_or(first);
                    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                        let count: u32 = digits.parse().map_err(|_| bad("count too large"))?;
                        (count, rest.trim())
                    } else {
                        (1, line)
                    }
                }
                None if line.chars().all(|c| c.is_ascii_digit()) => {
                    return Err(bad("a count with no card name"));
                }
                None => (1, line),
            };
            let name = strip_printing(name);
            if name.is_empty() {
                return Err(bad("a count with no card name"));
            }
            if count == 0 {
                continue;
            }
            let list = match target {
                Section::Main => &mut deck.main,
                Section::Sideboard => &mut deck.sideboard,
                Section::Skipped => continue,
            };
            match list.iter_mut().find(|e| e.name == name) {
                Some(e) => e.count += count,
                None => list.push(Entry::new(name, count)),
            }
        }
        if deck.main.is_empty() && deck.sideboard.is_empty() {
            return Err(DeckParseError::Empty);
        }
        Ok(deck)
    }

    /// The list as text; `parse` reads it back.
    pub fn to_text(&self) -> String {
        let mut out = String::from("Deck\n");
        for e in &self.main {
            writeln!(out, "{} {}", e.count, e.name).unwrap();
        }
        if !self.sideboard.is_empty() {
            out.push_str("\nSideboard\n");
            for e in &self.sideboard {
                writeln!(out, "{} {}", e.count, e.name).unwrap();
            }
        }
        out
    }

    /// Cards in the main deck.
    pub fn main_count(&self) -> u32 {
        self.main.iter().map(|e| e.count).sum()
    }

    /// Cards in the sideboard.
    pub fn sideboard_count(&self) -> u32 {
        self.sideboard.iter().map(|e| e.count).sum()
    }
}
