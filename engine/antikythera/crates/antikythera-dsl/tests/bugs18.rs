//! Forms the eighteenth wave's bugs branch binds or refuses: each gated
//! Match but did something other than what it printed.

use antikythera_core::card::CardPool;

/// Load one card with `line` (an ability line) into an empty pool; the
/// error's text, if any.
fn load_card(kind: &str, line: &str) -> Result<(), String> {
    let mut pool = CardPool::new();
    let text = format!("card \"Test\" {{\n  cost {{1}}\n  type {kind}\n  {line}\n}}\n");
    antikythera_dsl::load_into(&mut pool, &text)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The DSL text `line` formats back to.
fn formatted(kind: &str, line: &str) -> String {
    let text = format!("card \"Test\" {{\n  cost {{1}}\n  type {kind}\n  {line}\n}}\n");
    let cards = antikythera_dsl::parse::parse(&text).expect("parses");
    antikythera_dsl::format::format(&cards[0])
}

#[test]
fn a_granted_player_static_ability_loads() {
    // "Equipped creature has ... \"You can't lose the game ...\""
    // (Cloudsteel Kirin): once refused (it did nothing), a static grant
    // of a player-level ability now applies (`CardPool::
    // static_player_grants`, scenarios/agents/cloudsteel-kirin.scn).
    load_card(
        "Artifact — Equipment",
        "static equipped: has ability { you can't lose the game }\n  equip {2}",
    )
    .unwrap();
}

#[test]
fn a_delayed_trigger_about_a_target_names_its_controller() {
    // Searing Blood's "the creature's controller", written with the
    // target: in the delayed trigger it is the creature it is about.
    let out = formatted(
        "Instant",
        "spell: deal 2 damage to target creature; delayed target 1: { when that creature dies this turn, deal 3 damage to controller of the target 1 }",
    );
    assert!(out.contains("controller of the creature"), "{out}");
}

#[test]
fn trigger_never_on_dying_is_its_own_form() {
    // `trigger never ... when creature dies` was read as the enters form.
    let out = formatted(
        "Creature — Faerie\n  pt 1/2",
        "trigger never permanent when creature enters or dies",
    );
    assert!(out.contains("enters or dies"), "{out}");
    let e = load_card(
        "Creature — Faerie\n  pt 1/2",
        "trigger never permanent when creature attacks",
    )
    .unwrap_err();
    assert!(e.contains("attacks"), "{e}");
}

#[test]
fn the_revealed_cards_power_is_no_count() {
    // Sapling of Colfenor: `power of it` after a reveal read the attacker.
    let e = load_card(
        "Creature — Treefolk Shaman\n  pt 2/5",
        "triggered whenever this attacks: reveal top card; if it is creature card, you gain count equal power of it life",
    );
    assert!(e.is_err(), "{e:?}");
}

/// The compiled abilities of a card with `line`, as debug text.
fn compiled(kind: &str, line: &str) -> String {
    let mut pool = CardPool::new();
    let text = format!("card \"Test\" {{\n  cost {{1}}\n  type {kind}\n  {line}\n}}\n");
    let refs = antikythera_dsl::load_into(&mut pool, &text).expect("loads");
    let def = pool.get(refs[0]);
    def.ability_ids
        .iter()
        .map(|a| format!("{:?}", pool.ability(*a)))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn that_player_after_a_destroy_is_its_controller() {
    // Volatile Fault: "Destroy target nonbasic land an opponent controls.
    // That player may search ...": the land's controller, not its owner.
    let out = compiled(
        "Land — Cave",
        "activated {1}, {T}, sacrifice this: destroy target nonbasic land an opponent controls; that player may search basic land card to battlefield",
    );
    assert!(out.contains("ControllerOf"), "{out}");
    assert!(!out.contains("OwnerOf"), "{out}");
}
