//! The seams with the workspace, pinned by files in fixtures/seam/ that
//! workspace/test/seam.test.ts reads too: the guide export hillsim reads
//! (guides.json, written by the workspace), the report hillsim sends back
//! (report.json, written here) and how each side compares card names
//! (card-names.tsv). Regenerate a fixture after a deliberate change with
//! `UPDATE_SEAM=1 cargo test --release seam` here or
//! `UPDATE_SEAM=1 npm test -- seam` in workspace/, then run the other side.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::board::{self, Library, Mode};
use crate::study::{self, DeckIn, ENGINE_REV, Side};
use crate::trust::Trust;
use crate::{Named, Report};

fn seam(file: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/seam").join(file)
}

fn update() -> bool {
    std::env::var_os("UPDATE_SEAM").is_some()
}

/// The workspace's deck versions in the guide fixture, as lists hillsim reads.
fn fixture_decks(pool: &antikythera_core::card::CardPool) -> (Library, Vec<DeckIn>) {
    let path = seam("guides.json");
    let lib = Library::load(std::slice::from_ref(&path)).expect("the workspace's guide export parses");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let lines = |es: &Value| es.as_array().unwrap().iter().map(|e| format!("{} {}", e["qty"], e["name"].as_str().unwrap())).collect::<Vec<_>>().join("\n");
    let decks = file["decks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let text = format!("{}\n\n{}\n", lines(&d["main"]), lines(&d["side"]));
            study::deck_from_text(pool, &d["deck"].as_str().unwrap().to_lowercase().replace(' ', "-"), &text).expect("the engine has every card")
        })
        .collect();
    (lib, decks)
}

#[test]
fn seam_guides_from_the_workspace_plan_as_written() {
    let pool = antikythera_dsl::builtin_pool();
    let (lib, decks) = fixture_decks(&pool);
    let (prowess, control) = (&decks[0], &decks[1]);
    let p = board::plan(&pool, &lib, Mode::Guides, board::DEFAULT_CORE_OUTS, prowess, control);
    assert_eq!(p.source, "guide");
    assert_eq!(p.opponent, "Izzet Control");
    assert_eq!((p.play.branch_id.as_deref(), p.draw.branch_id.as_deref()), (Some("p"), Some("d")));
    assert_eq!((p.play.ins.clone(), p.draw.outs.clone()), (vec![("Negate".to_string(), 2)], vec![("Play with Fire".to_string(), 3)]));
    assert!(p.note.as_deref().is_some_and(|n| n.contains("vs Izzet Control if saw Abrade")), "{:?}", p.note);
    // Against a deck the guide doesn't name: the unknown-opponent branch, nothing to note.
    let dm = study::load_deck(&pool, &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14/dimir-midrange.txt")).unwrap();
    let q = board::plan(&pool, &lib, Mode::Guides, board::DEFAULT_CORE_OUTS, prowess, &dm);
    assert_eq!((q.source, q.play.branch_id.as_deref(), q.note.as_deref()), ("guide", Some("u"), None));
    // The opponent's version has no guide.
    let r = board::plan(&pool, &lib, Mode::Guides, board::DEFAULT_CORE_OUTS, control, prowess);
    assert!(r.note.as_deref().is_some_and(|n| n.contains("Izzet Control v1 has no frozen guide")), "{:?}", r.note);
}

#[test]
fn seam_card_names_compare_as_the_fixture_says() {
    let text = std::fs::read_to_string(seam("card-names.tsv")).unwrap();
    let rows: Vec<Vec<&str>> = text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| l.split('\t').collect()).collect();
    let col = |name: &str| rows[0].iter().position(|c| *c == name).unwrap();
    let same = |x: bool| if x { "same" } else { "different" };
    for r in &rows[1..] {
        assert_eq!(same(board::norm_card(r[0]) == board::norm_card(r[1])), r[col("sim_board")], "board::norm_card on {:?} and {:?}", r[0], r[1]);
        assert_eq!(same(crate::trust::key(r[0]) == crate::trust::key(r[1])), r[col("sim_trust")], "trust::key on {:?} and {:?}", r[0], r[1]);
    }
}

/// A JSON value's shape: keys and the kinds of their values, arrays by
/// their first element.
fn shape(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), shape(x))).collect()),
        Value::Array(a) => Value::Array(a.first().map(shape).into_iter().collect()),
        Value::Number(_) => "number".into(),
        Value::String(_) => "string".into(),
        Value::Bool(_) => "bool".into(),
        Value::Null => "null".into(),
    }
}

#[test]
fn seam_report_keeps_the_shape_the_workspace_reads() {
    let pool = Arc::new(antikythera_dsl::builtin_pool());
    let (lib, decks) = fixture_decks(&pool);
    let (a, b) = (Side { deck: &decks[0], pilot: "skilled-fast" }, Side { deck: &decks[1], pilot: "skilled-fast" });
    let plan = |me: &DeckIn, opp: &DeckIn| board::plan(&pool, &lib, Mode::Guides, board::DEFAULT_CORE_OUTS, me, opp);
    let (pa, pb) = (plan(a.deck, b.deck), plan(b.deck, a.deck));
    let s = crate::matches::run_matchup(&pool, &a, &b, Mode::Guides, [Some(&pa), Some(&pb)], 1, 1, &Trust::default());
    let c = crate::matches::run_control(&pool, &a, Some(&plan(a.deck, a.deck)), 1, 2);
    let report = Report {
        tool: Named { name: "hillsim", version: env!("CARGO_PKG_VERSION").into() },
        engine: Named { name: "antikythera", version: ENGINE_REV.into() },
        label: "exploratory simulation",
        board: Mode::Guides.label(),
        studies: vec![s],
        controls: vec![c],
        seconds: 0.0,
    };
    let mut got = serde_json::to_value(&report).unwrap();
    let file = seam("report.json");
    if update() {
        std::fs::write(&file, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
    }
    let want: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    // Values move with every change to the simulator; the shape must not without the workspace knowing.
    got["seconds"] = want["seconds"].clone();
    assert_eq!(
        serde_json::to_string_pretty(&shape(&got)).unwrap(),
        serde_json::to_string_pretty(&shape(&want)).unwrap(),
        "the report's shape changed: regenerate fixtures/seam/report.json (UPDATE_SEAM=1) and run the workspace's seam test"
    );
    // The notes the workspace shows are there.
    assert!(want["studies"][0]["a"]["board"]["note"].is_string() && want["studies"][0]["b"]["board"]["note"].is_string());
}
