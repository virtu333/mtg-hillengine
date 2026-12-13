//! Forms the wave of 2026-12-11's counts branch (group 15) adds: each
//! parses, formats back to itself, and loads.

use antikythera_core::card::CardPool;

fn text(kind: &str, line: &str) -> String {
    format!("card \"Test\" {{\n  cost {{1}}\n  type {kind}\n  {line}\n}}\n")
}

/// Parse, format, parse again: the same card; then load it.
fn round_trip(kind: &str, line: &str) {
    let t = text(kind, line);
    let cards = antikythera_dsl::parse::parse(&t).unwrap_or_else(|e| panic!("{line}: {e}"));
    let again = antikythera_dsl::format::format(&cards[0]);
    let back = antikythera_dsl::parse::parse(&again)
        .unwrap_or_else(|e| panic!("{line} formats as {again}: {e}"));
    assert_eq!(cards, back, "{line} formats as {again}");
    let mut pool = CardPool::new();
    antikythera_dsl::load_into(&mut pool, &t).unwrap_or_else(|e| panic!("{line}: {e}"));
}

#[test]
fn the_new_forms_round_trip() {
    for (kind, line) in [
        (
            "Sorcery",
            "spell: until end of turn, double target creature power x times",
        ),
        (
            "Instant",
            "spell: counter all other spells; draw count each spell countered this way cards",
        ),
        (
            "Instant",
            "spell: exile all other spells and counter all abilities",
        ),
        (
            "Sorcery",
            "spell: exile target creature or planeswalker; you gain count equal counters on target 1 life",
        ),
        (
            "Sorcery",
            "spell: destroy up to 3 another target nonland permanent; for each of those targets its controller: draw 1 card",
        ),
        (
            "Creature — Horror",
            "activated {2}{U}, {T}: shuffle this and target creature into library topped",
        ),
        (
            "Sorcery",
            "spell: up to 1 target player life total becomes half starting down",
        ),
        (
            "Sorcery",
            "spell: up to 3 target creature can't block this turn; destroy those targets that are Wall",
        ),
        (
            "Creature — Human",
            "activated {R/G}: target spell can't be countered",
        ),
        (
            "Sorcery",
            "spell: deal x damage divided evenly among any number of targets",
        ),
        (
            "Instant",
            "spell: deal count equal nonbasic land controller of target creature controls damage to target 1",
        ),
        (
            "Sorcery",
            "spell: target player reveals hand discarding 2 card joined",
        ),
        (
            "Sorcery",
            "spell: choose target player; return half up creature they 1 control to hand chosen",
        ),
        (
            "Instant",
            "spell: choose target creature you control and target creature an opponent controls; those targets each deal toughness damage to the other",
        ),
        (
            "Sorcery",
            "spell: target player chooses a card in hand and discards the rest",
        ),
        (
            "Sorcery",
            "spell: destroy target creature if target 1 is creature with least power of all",
        ),
        (
            "Artifact",
            "triggered at beginning of your upkeep step: destroy target nonland permanent with least mana value of all",
        ),
    ] {
        round_trip(kind, line);
    }
}
