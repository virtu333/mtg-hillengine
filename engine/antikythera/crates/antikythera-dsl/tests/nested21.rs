//! Abilities and mode lists compiled inside another ability keep the
//! enclosing ability's target map: an effect after them still names what
//! the effects before them did (KNOWN-ISSUES, twentieth wave: a nested
//! ability reset the enclosing state).

use antikythera_core::card::CardPool;

/// The compiled abilities of a sorcery with `line`, as debug text.
fn compiled(line: &str) -> String {
    let mut pool = CardPool::new();
    let text = format!("card \"Test\" {{\n  cost {{1}}\n  type Sorcery\n  {line}\n}}\n");
    let refs = antikythera_dsl::load_into(&mut pool, &text).expect("loads");
    let def = pool.get(refs[0]);
    def.ability_ids
        .iter()
        .map(|a| format!("{:?}", pool.ability(*a)))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_mode_list_keeps_the_creature_put_onto_the_battlefield() {
    // "You may put a creature card from your hand onto the battlefield.
    // Choose one — ... That creature gains haste.": the mode list reset
    // the spell's target map, so "that creature" became the triggering
    // object (a spell has none).
    let out = compiled(
        "spell: you may put creature card from hand onto battlefield; choose one {\n    mode: draw 1 card\n    mode: you gain 2 life\n  }; that creature gains haste indefinitely",
    );
    assert!(
        out.contains("Grant { keywords: [Haste], to: CreatedObject"),
        "{out}"
    );
    assert!(!out.contains("TriggeringObject"), "{out}");
}

#[test]
fn a_delayed_ability_with_a_reflexive_one_keeps_the_creature_put() {
    // The delayed builder puts the enclosing map back itself; the
    // reflexive ability's own targets inside it don't leak out either.
    let out = compiled(
        "spell: you may put creature card from hand onto battlefield; delayed this: { at beginning of the next end step, you may pay {1}; when you do, target creature gets +1/+1 }; that creature gains haste indefinitely",
    );
    assert!(
        out.contains("Grant { keywords: [Haste], to: CreatedObject"),
        "{out}"
    );
}
