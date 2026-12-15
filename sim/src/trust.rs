//! Card trust: which cards the correctness checks vouch for.
//!
//! Reads a tab-separated file with a header row and the columns `name`,
//! `status` and an optional `note`. Status is one of the spec's levels:
//! unsupported, compiles, tested, verified. A card that isn't in the file
//! is "unchecked". Without a file, every card is unchecked.
//!
//! "fixed-in-fork" counts as verified: hillsim runs on the team's fork,
//! where those fixes are in.

use std::collections::HashMap;

use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct CardStatus {
    pub name: String,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Default)]
pub struct Trust {
    cards: HashMap<String, (String, String)>,
}

impl Trust {
    pub fn load(path: &std::path::Path) -> Result<Trust, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut lines = text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
        let header: Vec<String> = lines
            .next()
            .ok_or_else(|| format!("{}: empty", path.display()))?
            .split('\t')
            .map(|h| h.trim().to_ascii_lowercase())
            .collect();
        let col = |n: &str| header.iter().position(|h| h == n);
        let (Some(ni), Some(si)) = (col("name"), col("status")) else {
            return Err(format!("{}: needs name and status columns", path.display()));
        };
        let noi = col("note");
        let mut cards = HashMap::new();
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            let (Some(n), Some(s)) = (f.get(ni), f.get(si)) else { continue };
            let note = noi.and_then(|i| f.get(i)).map_or("", |s| s.trim());
            cards.insert(key(n), (s.trim().to_ascii_lowercase(), note.to_string()));
        }
        Ok(Trust { cards })
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Cards from `names` whose status is not "verified". Basic lands are
    /// taken as verified.
    pub fn below_verified(&self, names: &[String]) -> Vec<CardStatus> {
        names
            .iter()
            .filter(|n| !is_basic(n))
            .filter_map(|n| {
                let (status, note) = self
                    .cards
                    .get(&key(n))
                    .cloned()
                    .unwrap_or_else(|| ("unchecked".into(), String::new()));
                (status != "verified" && status != "fixed-in-fork").then(|| CardStatus { name: n.clone(), status, note })
            })
            .collect()
    }
}

pub(crate) fn key(n: &str) -> String {
    n.trim().to_lowercase()
}

fn is_basic(n: &str) -> bool {
    matches!(n, "Plains" | "Island" | "Swamp" | "Mountain" | "Forest" | "Wastes")
}
