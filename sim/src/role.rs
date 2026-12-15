//! A deck's role, read from its list: the kind of game it is built to
//! play. The pilot knows both lists (it deals the hidden cards from them),
//! so a role is read from the cards a player owns: in library, hand,
//! graveyard and exile, on the battlefield (phased out too) and on the
//! stack. The
//! thresholds are the ones the sideboard planner reads an opponent by
//! (`board.rs`, `score`): at most 10 creatures is a control deck, and 16
//! or more with a mean mana value of 2.8 or less an aggressive one. What
//! a control deck does by its role is in `policy.rs` (`control`).
//!
//! `hillsim cards LISTS` prints the role of each list.

use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::ids::PlayerId;
use antikythera_core::state::{GameState, ObjKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Control,
    Midrange,
    Aggro,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Control => "control",
            Role::Midrange => "midrange",
            Role::Aggro => "aggro",
        }
    }
}

/// Fewer nonland cards in sight than this says too little about the deck.
const ENOUGH: u32 = 25;

/// The role of a deck with this many creatures among `nonland` nonland
/// cards, whose mana values add up to `mv`.
pub fn from_counts(creatures: u32, nonland: u32, mv: u32) -> Role {
    if nonland < ENOUGH {
        Role::Midrange
    } else if creatures <= 10 {
        Role::Control
    } else if creatures >= 16 && f64::from(mv) <= 2.8 * f64::from(nonland) {
        Role::Aggro
    } else {
        Role::Midrange
    }
}

/// The role of a list (a main deck), with its creatures, nonland cards
/// and their mean mana value: what `hillsim cards` prints.
pub fn of_list(pool: &CardPool, main: &[CardRef]) -> (Role, u32, u32, f64) {
    let (mut creatures, mut nonland, mut mv) = (0, 0, 0);
    for card in main.iter().map(|r| pool.get(*r)).filter(|c| !c.is_land()) {
        nonland += 1;
        mv += card.mana_cost.mana_value();
        creatures += u32::from(card.is_creature());
    }
    (from_counts(creatures, nonland, mv), creatures, nonland, if nonland == 0 { 0.0 } else { f64::from(mv) / f64::from(nonland) })
}

/// The role of the deck `p` plays: the cards it owns, as printed. Tokens
/// and abilities on the stack are no cards of the list.
pub fn of(state: &GameState, p: PlayerId) -> Role {
    let pl = state.player(p);
    let phased = state.phased_out.iter().map(|x| x.id);
    let ids = pl.library.iter().chain(&pl.hand).chain(&pl.graveyard).chain(&pl.exile).chain(&state.battlefield).chain(&state.stack).copied().chain(phased);
    let (mut creatures, mut nonland, mut mv) = (0, 0, 0);
    for id in ids {
        let Some(o) = state.objects.get(id) else { continue };
        if o.owner != p || o.kind != ObjKind::Card {
            continue;
        }
        let card = state.pool.get(o.card);
        if card.is_land() {
            continue;
        }
        nonland += 1;
        mv += card.mana_cost.mana_value();
        creatures += u32::from(card.is_creature());
    }
    from_counts(creatures, nonland, mv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_of_the_registered_lists() {
        let pool = antikythera_dsl::builtin_pool();
        let role = |name: &str| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14").join(format!("{name}.txt"));
            of_list(&pool, &crate::study::load_deck(&pool, &path).expect("loads").main).0
        };
        // No creature, or one, among 34 nonland cards.
        assert_eq!(role("4c-control"), Role::Control);
        assert_eq!(role("azorius-control"), Role::Control);
        // 29 creatures at a mean mana value of 2.
        assert_eq!(role("selesnya-aggro"), Role::Aggro);
        // 22 creatures, but at a mean over 3.
        assert_eq!(role("mono-green-landfall"), Role::Midrange);
        // 12 creatures.
        assert_eq!(role("izzet-spellementals"), Role::Midrange);
        // The name is not the list: 19 creatures.
        assert_eq!(role("dimir-control"), Role::Midrange);
    }

    #[test]
    fn roles_from_counts() {
        assert_eq!(from_counts(0, 34, 109), Role::Control);
        assert_eq!(from_counts(10, 34, 68), Role::Control);
        assert_eq!(from_counts(11, 34, 109), Role::Midrange);
        assert_eq!(from_counts(16, 37, 103), Role::Aggro);
        assert_eq!(from_counts(16, 37, 104), Role::Midrange);
        // A few cards of a deck say nothing.
        assert_eq!(from_counts(0, 8, 20), Role::Midrange);
    }
}
