//! The round-trip gate over the built-in corpus, when the Scryfall snapshot
//! is present (`aky-cards ingest --locked`); skipped otherwise so builds
//! never need the network.

use antikythera_cards::{DataDir, gate};

#[test]
fn corpus_round_trips_to_oracle_text() {
    let data = DataDir::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data"));
    if !gate::snapshot_present(&data) {
        eprintln!("no Scryfall snapshot; skipping the round-trip gate");
        return;
    }
    let cards = antikythera_dsl::builtin_cards().unwrap();
    let errors = antikythera_dsl::compile::compile_errors(&cards);
    let errors: std::collections::HashMap<&str, &str> = errors
        .iter()
        .map(|e| (e.card.as_str(), e.message.as_str()))
        .collect();
    let rows = gate::run(&data, &cards, &errors).unwrap();
    let bad: Vec<String> = rows
        .iter()
        .filter(|r| {
            matches!(
                r.status,
                gate::Status::Mismatch
                    | gate::Status::NotInSnapshot
                    | gate::Status::HeaderMismatch(_)
                    | gate::Status::CompileError(_)
            )
        })
        .map(|r| {
            format!(
                "{}: {:?}\n  rendered: {:?}\n  oracle:   {:?}",
                r.name, r.status, r.rendered, r.oracle
            )
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} card(s) fail the gate:\n{}",
        bad.len(),
        bad.join("\n")
    );
    let matched = rows
        .iter()
        .filter(|r| r.status == gate::Status::Match)
        .count();
    assert!(matched >= 100, "only {matched} matched");
}

/// The committed legality table is what the snapshot gives, so a new
/// `ingest` can't leave it behind unnoticed.
#[test]
fn legality_table_matches_the_snapshot() {
    let data = DataDir::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data"));
    if !gate::snapshot_present(&data) {
        eprintln!("no Scryfall snapshot; skipping the legality table check");
        return;
    }
    let committed =
        std::fs::read_to_string(antikythera_cards::legality::table_path(&data)).unwrap();
    let stamp = antikythera_formats::LegalityTable::builtin()
        .snapshot()
        .to_string();
    let built = antikythera_cards::legality::build(&data, &stamp).unwrap();
    assert!(
        built.to_text() == committed,
        "data/formats/legality.tsv is out of date; run `aky-cards legality`"
    );
}
