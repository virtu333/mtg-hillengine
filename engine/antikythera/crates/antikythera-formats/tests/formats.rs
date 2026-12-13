//! Deck lists and deck validation against the committed legality table
//! and the built-in card pool.

use antikythera_formats::{
    Deck, Entry, Format, LegalityTable, Problem, Status, check_constructed, check_implemented,
    check_limited, normalize, resolve,
};

const BURN: &str = "\
4 Goblin Guide
4 Monastery Swiftspear
4 Eidolon of the Great Revel
4 Lightning Bolt
4 Lava Spike
4 Rift Bolt
4 Boros Charm
4 Searing Blaze
4 Skullcrack
4 Lightning Helix
20 Mountain

3 Smash to Smithereens
4 Path to Exile
";

fn table() -> &'static LegalityTable {
    LegalityTable::builtin()
}

fn deck(text: &str) -> Deck {
    Deck::parse(text).unwrap()
}

/// Sixty cards: `lines`, filled up with Mountains.
fn padded(lines: &str) -> Deck {
    let mut d = deck(lines);
    let n = d.main_count();
    assert!(n <= 60, "{n} cards before padding");
    if n < 60 {
        d.main.push(Entry::new("Mountain", 60 - n));
    }
    d
}

#[test]
fn deck_list_forms() {
    let d = deck(BURN);
    assert_eq!((d.main_count(), d.sideboard_count()), (60, 7));
    assert_eq!(d.main[0], Entry::new("Goblin Guide", 4));

    let arena = deck(
        "Companion\n1 Lurrus of the Dream-Den (IKO) 226\n\nDeck\n4x Opt (XLN) 65\n\
         2 Fire // Ice (MH2) 290\nIsland\n\nSideboard\n1 Lurrus of the Dream-Den (IKO) 226\n",
    );
    assert_eq!(
        arena.main,
        vec![
            Entry::new("Opt", 4),
            Entry::new("Fire // Ice", 2),
            Entry::new("Island", 1)
        ]
    );
    assert_eq!(
        arena.sideboard,
        vec![Entry::new("Lurrus of the Dream-Den", 1)]
    );

    let mtgo = deck("# burn\n4 Lava Spike\n2 Lava Spike\nSB: 2 Skullcrack\n1 Mountain\n");
    assert_eq!(
        mtgo.main,
        vec![Entry::new("Lava Spike", 6), Entry::new("Mountain", 1)]
    );
    assert_eq!(mtgo.sideboard, vec![Entry::new("Skullcrack", 2)]);

    assert_eq!(deck(&d.to_text()), d);
    assert!(Deck::parse("\n# nothing\n").is_err());
    assert!(Deck::parse("4\n").is_err());
}

#[test]
fn table_round_trips_and_finds_names() {
    let t = table();
    assert!(t.len() > 30_000, "{} cards", t.len());
    assert_ne!(t.snapshot(), "");
    let again = LegalityTable::parse(&t.to_text()).unwrap();
    assert_eq!(again.to_text(), t.to_text());

    assert_eq!(normalize("Fire/Ice"), "fire // ice");
    assert_eq!(normalize("  Lim-Dûl's   Vault "), "lim-dul's vault");
    for (given, full) in [
        ("fire / ice", "Fire // Ice"),
        (
            "Delver of Secrets",
            "Delver of Secrets // Insectile Aberration",
        ),
        ("Nazgul", "Nazgûl"),
        ("LIGHTNING BOLT", "Lightning Bolt"),
    ] {
        assert_eq!(t.get(given).map(|c| c.name.as_str()), Some(full), "{given}");
    }
    assert!(t.get("Lightning Blot").is_none());

    let lotus = t.get("Black Lotus").unwrap();
    assert_eq!(lotus.status(Format::Vintage), Status::Restricted);
    assert_eq!(lotus.status(Format::Legacy), Status::Banned);
    assert_eq!(lotus.status(Format::Modern), Status::NotLegal);
    assert_eq!(lotus.limit_in(Format::Vintage), Some(1));
    assert_eq!(t.get("Forest").unwrap().max_copies, None);
    assert_eq!(t.get("Snow-Covered Island").unwrap().max_copies, None);
    assert_eq!(t.get("Relentless Rats").unwrap().max_copies, None);
    assert_eq!(t.get("Seven Dwarves").unwrap().max_copies, Some(7));
    assert_eq!(t.get("Nazgûl").unwrap().max_copies, Some(9));
    assert_eq!(t.get("Lightning Bolt").unwrap().max_copies, Some(4));
}

#[test]
fn a_legal_deck_has_no_problems() {
    assert_eq!(check_constructed(&deck(BURN), Format::Modern, table()), []);
    assert_eq!(check_constructed(&deck(BURN), Format::Legacy, table()), []);
}

#[test]
fn deck_and_sideboard_size() {
    let mut d = deck(BURN);
    d.main.last_mut().unwrap().count = 19;
    d.sideboard.push(Entry::new("Rest in Peace", 4));
    d.sideboard.push(Entry::new("Deflecting Palm", 4));
    d.sideboard.push(Entry::new("Roiling Vortex", 1));
    assert_eq!(
        check_constructed(&d, Format::Modern, table()),
        [
            Problem::MainTooSmall { have: 59, min: 60 },
            Problem::SideboardTooLarge { have: 16, max: 15 },
        ]
    );
}

#[test]
fn format_pool_and_ban_list() {
    // Goblin Guide was never printed at common; Lightning Bolt was.
    let problems = check_constructed(&deck(BURN), Format::Pauper, table());
    assert!(
        problems.contains(&Problem::NotLegal {
            name: "Goblin Guide".to_string(),
            format: Format::Pauper,
            banned: false,
        }),
        "{problems:?}"
    );
    assert!(
        !problems
            .iter()
            .any(|p| matches!(p, Problem::NotLegal { name, .. } if name == "Lightning Bolt"))
    );

    let d = padded("1 Black Lotus\n1 Lightning Blot\n");
    assert_eq!(
        check_constructed(&d, Format::Vintage, table()),
        [Problem::UnknownCard {
            name: "Lightning Blot".to_string()
        }]
    );
    assert_eq!(
        check_constructed(&padded("1 Black Lotus\n"), Format::Legacy, table()),
        [Problem::NotLegal {
            name: "Black Lotus".to_string(),
            format: Format::Legacy,
            banned: true,
        }]
    );
}

#[test]
fn copy_limits() {
    // Main deck and sideboard count together, under one name however the
    // list spells it.
    let mut d = padded("3 Fire // Ice\n1 fire / ice\n");
    d.sideboard.push(Entry::new("Fire", 1));
    assert_eq!(
        check_constructed(&d, Format::Modern, table()),
        [Problem::TooManyCopies {
            name: "Fire // Ice".to_string(),
            have: 5,
            max: 4,
            restricted: false,
        }]
    );

    assert_eq!(
        check_constructed(&padded("2 Black Lotus\n"), Format::Vintage, table()),
        [Problem::TooManyCopies {
            name: "Black Lotus".to_string(),
            have: 2,
            max: 1,
            restricted: true,
        }]
    );

    let any = padded("40 Relentless Rats\n20 Swamp\n");
    assert_eq!(check_constructed(&any, Format::Legacy, table()), []);
    assert_eq!(
        check_constructed(
            &padded("9 Nazgul\n7 Seven Dwarves\n"),
            Format::Modern,
            table()
        ),
        []
    );
    assert_eq!(
        check_constructed(
            &padded("10 Nazgûl\n8 Seven Dwarves\n"),
            Format::Modern,
            table()
        ),
        [
            Problem::TooManyCopies {
                name: "Nazgûl".to_string(),
                have: 10,
                max: 9,
                restricted: false,
            },
            Problem::TooManyCopies {
                name: "Seven Dwarves".to_string(),
                have: 8,
                max: 7,
                restricted: false,
            },
        ]
    );
}

#[test]
fn limited_decks_come_from_the_pool() {
    let pool = deck("3 Lightning Bolt\n1 Fire // Ice\n30 Grizzly Bears\n").main;
    // No copy limit, any number of basic lands, and a small sideboard of
    // whatever is left.
    let ok = deck(
        "3 Lightning Bolt\n20 Grizzly Bears\n17 Mountain\n\nSideboard\n10 Grizzly Bears\n1 Fire\n",
    );
    assert_eq!(check_limited(&ok, &pool, Some(table())), []);

    let bad = deck("4 Lightning Bolt\n20 Grizzly Bears\n1 Snow-Covered Mountain\n14 Mountain\n");
    assert_eq!(
        check_limited(&bad, &pool, Some(table())),
        [
            Problem::MainTooSmall { have: 39, min: 40 },
            Problem::NotInPool {
                name: "Lightning Bolt".to_string(),
                have: 4,
                available: 3,
            },
            Problem::NotInPool {
                name: "Snow-Covered Mountain".to_string(),
                have: 1,
                available: 0,
            },
        ]
    );
}

#[test]
fn engine_coverage_is_a_separate_question() {
    let pool = antikythera_dsl::builtin_pool();
    let d = deck("4 Lightning Bolt\n2 fire / ice\n54 Mountain\n\nSideboard\n1 Lightning Blot\n");
    assert_eq!(
        check_implemented(&d, &pool, Some(table())),
        [Problem::NotImplemented {
            name: "Lightning Blot".to_string()
        }]
    );
    assert!(resolve(&d, &pool, Some(table())).is_err());

    let d = deck("4 Lightning Bolt\n2 fire / ice\n54 Mountain\n\nSideboard\n2 Fire // Ice\n");
    let r = resolve(&d, &pool, Some(table())).unwrap();
    assert_eq!((r.main.len(), r.sideboard.len()), (60, 2));
    assert_eq!(pool.get(r.main[4]).name, "Fire // Ice");
    assert_eq!(r.main[4], r.sideboard[0]);

    // A token has a definition and is not a card a deck can hold.
    let token = pool
        .iter()
        .find(|(_, def)| def.token)
        .map(|(_, def)| def.name.clone())
        .unwrap();
    if table().get(&token).is_none() {
        let d = deck(&format!("1 {token}\n"));
        assert_eq!(check_implemented(&d, &pool, None).len(), 1, "{token}");
    }
}

#[test]
fn problems_say_what_to_change() {
    let text: Vec<String> = [
        Problem::MainTooSmall { have: 57, min: 60 },
        Problem::TooManyCopies {
            name: "Opt".to_string(),
            have: 5,
            max: 4,
            restricted: false,
        },
        Problem::NotInPool {
            name: "Opt".to_string(),
            have: 2,
            available: 1,
        },
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(
        text,
        [
            "main deck has 57 cards; the minimum is 60 (add 3)",
            "Opt: 5 copies in main deck and sideboard together; the limit is 4",
            "Opt: 2 in the deck, only 1 in your card pool",
        ]
    );
}
