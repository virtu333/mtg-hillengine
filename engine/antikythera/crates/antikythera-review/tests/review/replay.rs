//! What a replay holds, for any recorded game.

use std::collections::BTreeSet;

use antikythera_core::record::DecisionNote;
use antikythera_review::{Obj, Snapshot, replay};
use serde_json::Value;

use crate::{games, pool};

/// Every object a snapshot shows, wherever it is.
fn objects(s: &Snapshot) -> impl Iterator<Item = &Obj> {
    let b = &s.board;
    b.players
        .iter()
        .flat_map(|p| p.hand.iter().chain(&p.graveyard).chain(&p.exile))
        .chain(&b.battlefield)
        .chain(&b.stack)
        .chain(&b.command)
}

#[test]
fn one_step_per_action_and_the_final_state() {
    for rec in games() {
        let played = replay(&pool(), rec).unwrap();
        assert_eq!(played.kind, "game");
        assert_eq!(played.steps.len(), rec.actions.len() + 1);
        for (i, (s, action)) in played.steps.iter().zip(&rec.actions).enumerate() {
            assert_eq!(s.index, i);
            assert!(s.over.is_none(), "step {i} is over before the last");
            let d = s.decision.as_ref().expect("a decision at every action");
            assert_eq!(d.chosen, Some(*action));
            assert!(
                (*action as usize) < d.options.len(),
                "step {i} chose option {action} of {}",
                d.options.len()
            );
            assert!(d.player < 2);
            assert!(d.options.iter().all(|o| !o.is_empty()));
        }
        let last = played.steps.last().unwrap();
        assert_eq!(last.index, rec.actions.len());
        assert!(last.decision.is_none());
        let winner = match rec.result.expect("a finished game") {
            antikythera_core::state::GameResult::Win { winner } => format!("P{}", winner.0 + 1),
            antikythera_core::state::GameResult::Draw => "draw".to_string(),
        };
        assert_eq!(last.over.as_deref(), Some(winner.as_str()));
        assert_eq!(last.turn, rec.turns);
    }
}

#[test]
fn steps_are_in_game_order() {
    for rec in games() {
        let played = replay(&pool(), rec).unwrap();
        // Mulligans are decided before the first turn.
        assert!(played.steps[0].turn <= 1);
        for pair in played.steps.windows(2) {
            assert!(pair[0].turn <= pair[1].turn);
            assert!(pair[1].turn <= pair[0].turn + 1, "a turn was skipped");
        }
        // The events are the game's log cut at the decisions: something
        // happens in every game, and the page marks the turn by them.
        assert!(played.steps.iter().any(|s| !s.events.is_empty()));
        assert!(played.steps.iter().all(|s| !s.text.is_empty()));
    }
}

#[test]
fn every_card_named_is_in_the_table() {
    for rec in games() {
        let played = replay(&pool(), rec).unwrap();
        for s in &played.steps {
            for o in objects(s) {
                let card = played
                    .cards
                    .get(&o.card)
                    .unwrap_or_else(|| panic!("step {}: {} has no card", s.index, o.name));
                assert_ne!(card.name, "");
                if let Some(under) = o.face_down {
                    assert!(played.cards.contains_key(&under));
                }
            }
        }
        for card in played.cards.values() {
            assert!(card.faces.iter().all(|f| played.cards.contains_key(f)));
        }
        // The decks are in it by name: the opening hands alone show both.
        let named: BTreeSet<&str> = played.cards.values().map(|c| c.name.as_str()).collect();
        for deck in &rec.decks {
            assert!(deck.iter().any(|name| named.contains(name.as_str())));
        }
    }
}

#[test]
fn the_board_is_consistent_at_every_step() {
    for rec in games() {
        let played = replay(&pool(), rec).unwrap();
        for s in &played.steps {
            let b = &s.board;
            assert_eq!(b.players.len(), 2);
            for p in &b.players {
                // A reviewer sees both hands.
                assert_eq!(p.hand.len(), p.hand_count, "step {}", s.index);
            }
            let mut ids = BTreeSet::new();
            for o in objects(s) {
                assert!(ids.insert(&o.id), "step {}: {} twice", s.index, o.id);
                assert!(o.controller < 2 && o.owner < 2);
            }
            let field: BTreeSet<&str> = b.battlefield.iter().map(|o| o.id.as_str()).collect();
            for o in &b.battlefield {
                for other in o.blocking.iter().chain(&o.attached_to) {
                    assert!(
                        field.contains(other.as_str()),
                        "step {}: {} refers to {other}, which is not on the battlefield",
                        s.index,
                        o.id
                    );
                }
                if let Some(who) = &o.attacking {
                    assert!(who.starts_with('P') || field.contains(who.as_str()));
                }
            }
        }
        // The game starts with seven cards each and twenty life.
        let first = &played.steps[0].board;
        assert!(first.players.iter().all(|p| p.life == 20));
        assert!(first.battlefield.is_empty() && first.stack.is_empty());
    }
}

#[test]
fn replaying_twice_gives_the_same_replay() {
    let rec = &games()[0];
    let a = serde_json::to_value(replay(&pool(), rec).unwrap()).unwrap();
    let b = serde_json::to_value(replay(&pool(), rec).unwrap()).unwrap();
    assert_eq!(a, b);
}

#[test]
fn a_models_note_is_beside_its_decision() {
    let mut rec = games()[0].clone();
    let at = rec.actions.len() / 2;
    rec.notes.push(DecisionNote {
        action: at,
        player: 0,
        reasoning: "Attack: they have no blockers.".to_string(),
        input_tokens: 1200,
        output_tokens: 40,
        ..DecisionNote::default()
    });
    let played = replay(&pool(), &rec).unwrap();
    for s in &played.steps {
        let note = s.decision.as_ref().and_then(|d| d.note.as_ref());
        if s.index == at {
            let note = note.expect("the note at its action");
            assert_eq!(note.reasoning, "Attack: they have no blockers.");
            assert_eq!(note.input_tokens, 1200);
        } else {
            assert!(note.is_none(), "step {} has a note", s.index);
        }
    }
}

#[test]
fn a_record_that_does_not_replay_is_an_error() {
    let mut rec = games()[0].clone();
    rec.actions[4] = 9999;
    let err = replay(&pool(), &rec).unwrap_err();
    assert!(format!("{err:#}").contains("action 4 rejected"), "{err:#}");

    let mut rec = games()[0].clone();
    rec.decks[0][0] = "No Such Card".to_string();
    let err = replay(&pool(), &rec).unwrap_err();
    assert!(format!("{err:#}").contains("not in the corpus"), "{err:#}");
}

/// Every key path in a value. Object lists share one entry (`obj`), so the
/// result does not depend on which zones a game happened to fill, and the
/// card table's keys are card numbers, which are not part of the shape.
fn paths(v: &Value, at: &str, out: &mut BTreeSet<String>) {
    const OBJECTS: [&str; 6] = [
        "hand",
        "graveyard",
        "exile",
        "battlefield",
        "stack",
        "command",
    ];
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                let here = if at == "cards" {
                    "cards.*".to_string()
                } else if at.is_empty() {
                    k.clone()
                } else {
                    format!("{at}.{k}")
                };
                out.insert(here.clone());
                if OBJECTS.contains(&k.as_str()) {
                    for o in child.as_array().into_iter().flatten() {
                        paths(o, "obj", out);
                    }
                } else {
                    paths(child, &here, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if item.is_object() {
                    paths(item, &format!("{at}[]"), out);
                }
            }
        }
        _ => {}
    }
}

/// The page reads these fields by name. A change here is a change to make
/// in `static/index.html` too; rewrite the file with
/// `MTG_REVIEW_BLESS=1 cargo test -p antikythera-review --test review`.
#[test]
fn the_replay_has_the_shape_the_page_reads() {
    let mut rec = games()[0].clone();
    rec.notes.push(DecisionNote {
        action: 0,
        reasoning: "Keep.".to_string(),
        ..DecisionNote::default()
    });
    let mut found = BTreeSet::new();
    for rec in std::iter::once(&rec).chain(games()) {
        let played = replay(&pool(), rec).unwrap();
        paths(&serde_json::to_value(&played).unwrap(), "", &mut found);
    }
    let text = found.iter().fold(String::new(), |all, p| all + p + "\n");
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/review/replay-shape.txt");
    if std::env::var_os("MTG_REVIEW_BLESS").is_some() {
        std::fs::write(&file, &text).unwrap();
    }
    let expected = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        text == expected,
        "the replay's fields changed.\nadded: {:?}\nremoved: {:?}",
        text.lines()
            .filter(|l| !expected.lines().any(|e| e == *l))
            .collect::<Vec<_>>(),
        expected
            .lines()
            .filter(|l| !text.lines().any(|t| t == *l))
            .collect::<Vec<_>>(),
    );
}
