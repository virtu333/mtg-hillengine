# Phase matchup interaction tests

Goal: the team can trust Phase (vendored at `engine/phase/`) on the interactions
that decide matchups between our six St. Louis candidates (Azorius Momo, Dimir
Midrange, Dimir Control, Mono-Green Landfall, Selesnya Landfall, Selesnya
Michelangelo) and the main gauntlet decks (`workspace/seed/decks`). Parser
coverage says a card is understood; these tests check that the cards do the
right thing together in a game.

## What is tested

Fifty interactions (M01-M50), chosen from the decks' Oracle text and rulings,
each split into sub-cases: 352 GameScenario tests on real cards, in
`engine/phase/crates/engine/tests/integration/` (target `integration_5`):

| File | Interactions |
|---|---|
| `team_matchup_kaito.rs` | M01-M06, M25, M26, M30, M31 |
| `team_matchup_dimir_control.rs` | M19-M23, M27-M29, M45, M46 |
| `team_matchup_momo.rs` | M07-M10, M24, M36-M39, M47 |
| `team_matchup_landfall.rs` | M11-M15, M32-M35, M48 |
| `team_matchup_michelangelo.rs` | M16-M18, M40-M44, M49, M50 |

Test names start with the interaction id (`m03c_...`). Each test's doc comment
says what it shows and the Oracle text, ruling or CR rule it rests on.

| Id | Interaction | Priority |
|---|---|---|
| M01 | Ninjutsu after blockers: Kaito deals damage, Enduring Curiosity draws, Kaito's 0 counts the life loss | P1 |
| M02 | Ninjutsu timing windows; first-strike step; enters attacking the same planeswalker | P1 |
| M03 | Kaito under Tishana's Tidebinder (team judge ruling) | P1 |
| M04 | Kaito: hexproof/targeting windows, damage while a creature, own sweepers | P1 |
| M05 | Enduring Curiosity dies, returns as a noncreature enchantment, still draws; second removal sticks | P1 |
| M06 | Enduring Curiosity does not return: exile replacements and ability loss | P1 |
| M07 | Momo's cost reduction: first flying non-Lemur creature spell each of your turns, generic only | P1 |
| M08 | Sage of the Skies copy trigger: second spell, token copy, Momo triggers twice, counterspell windows | P1 |
| M09 | Warp + Daydream keeps the creature; warp exile and recast rules | P1 |
| M10 | Quantum Riddler's draw replacement | P1 |
| M11 | Fabled Passage: two landfall batches in one turn with several landfall permanents | P1 |
| M12 | Icetill Explorer: replaying Fabled Passage from the graveyard, land-play accounting | P1 |
| M13 | Earthbender Ascension's reflexive trigger and Mossborn Hydra: order changes the result | P1 |
| M14 | Earthbending a fetch land: sacrificing it returns it | P1 |
| M15 | Earthbent land vs sweepers, removal and bounce | P1 |
| M16 | Michelangelo with one and two Ouroboroids | P1 |
| M17 | Pawpatch Recruit and Surrak when the opponent targets | P1 |
| M18 | Doorkeeper Thrull / Karn / Torpor Orb: which abilities are shut off | P1 |
| M19 | Superior Spider-Man copying Deceit: mana spent, 4/4, not legendary, exile of the copied card | P1 |
| M20 | Evoked Deceit under Doorkeeper Thrull / Torpor Orb stays | P1 |
| M21 | Mana value on the stack and on the battlefield: Spell Snare / Disdainful Stroke legality | P1 |
| M22 | "Can't be countered", ward, and No More Lies' exile | P1 |
| M23 | Great Hall of the Biblioplex and Tablet of Discovery: restricted mana | P1 |
| M24 | Springleaf Drum, summoning sickness, and the turn-2 double Sage | P1 |
| M25 | Kaito's ninjutsu countered by Tishana's Tidebinder | P2 |
| M26 | Stun counters: Kaito's -2 and Floodpits Drowner | P2 |
| M27 | Salt Vampire's forced draw into Quantum Riddler | P2 |
| M28 | Requiting Hex: what "mana value 2 or less" can hit, and blight | P2 |
| M29 | Evoked Deceit + Three Steps Ahead with the sacrifice trigger on the stack | P2 |
| M30 | "Players can't gain life" (Sunspine Lynx, Giant Cindermaw) vs our lifegain | P2 |
| M31 | Tishana's Tidebinder vs landfall: countering a fetch activation or a landfall trigger | P2 |
| M32 | Wan Shi Tong, Librarian vs opponents' library searches | P2 |
| M33 | Mightform Harmonizer and Mossborn Hydra: doubling order | P2 |
| M34 | Sapling Nursery: affinity for Forests, and its indestructible ability vs sweepers | P2 |
| M35 | Petrified Hamlet naming a fetch land | P2 |
| M36 | Practiced Offense: double strike + lifelink, partial targets, flashback | P2 |
| M37 | Daydream and Nurturing Pixie: new-object and token cases | P2 |
| M38 | Avatar's Wrath: airbend, tokens, earthbent lands, and the casting lock | P2 |
| M39 | Rest in Peace: what stops working | P2 |
| M40 | Michelangelo + Guiding Hydra + Ouroboroid at beginning of combat: order | P2 |
| M41 | Ambitious Augmenter: increment and the Fractal, with and without Michelangelo | P2 |
| M42 | Practiced Offense + Michelangelo + Bejeweled Warg: double strike triggers between damage steps | P2 |
| M43 | Brightglass Gearhulk: first strike + trample vs a deathtouch blocker | P2 |
| M44 | Sheltered by Ghosts and Seam Rip: exile "until it leaves" | P2 |
| M45 | We Say Thee Nay!: teamwork and paying the tax with restricted mana | P2 |
| M46 | Cavern of Souls: spending restriction and "can't be countered" | P2 |
| M47 | Clarion Conqueror: which activations are stopped | P2 |
| M48 | Carnivorous Cultivator: prepared, Enroot, and Icetill Explorer | P3 |
| M49 | Meltstrider's Resolve: Aura with an enters fight | P3 |
| M50 | Sunderflock: mass bounce vs tokens, copies, Kaito, earthbent lands | P3 |

Rulings used: Kaito, Bane of Nightmares under Tishana's Tidebinder on his
controller's turn stays a 3/4 Ninja creature and loses hexproof (team judge
ruling, CR 613.6).

## Engine bugs found and fixed

Every failure was checked against the Oracle text, the rulings and the CR
before it was called an engine bug; several first failures were test mistakes.

| Card | What was wrong | Fix |
|---|---|---|
| Kaito, Bane of Nightmares | while a creature on his controller's turn (under Tidebinder) his loyalty abilities were refused | a loyalty ability belongs to any permanent (CR 606.3), `planeswalker.rs` |
| Tishana's Tidebinder | its enters trigger was offered itself as a target | a stack object is never its own target (CR 115.5), `targeting.rs` |
| Day of Black Sun | destroyed nothing | "destroy those creatures" reads the creatures that lost their abilities (CR 608.2c), `effects/destroy.rs` |
| Deadly Cover-Up | couldn't be cast unless an opponent had a card in their graveyard | the exiled card is chosen on resolution, not targeted (CR 115.10a, 608.2d), parser + same-name search forwarding |
| Avatar's Wrath | with no creature chosen it airbent nothing | "up to one" may choose none; "all other creatures" still applies (CR 115.6), `phase-ast` |
| Clarion Conqueror | also stopped abilities of cards in graveyards and hands (ninjutsu) | battlefield permanents only (CR 109.2), `filter.rs` |
| Surrak, Elusive Hunter | never drew when an opponent targeted our creature spell | "a creature spell" means the spell on the stack (CR 109.2b), parser + trigger matcher |
| Tablet of Discovery | automatic payment never used its {R}{R} | the planner takes the wider row when the narrower one leaves the cost short (CR 106.6, 601.2g) |
| Springleaf Drum | automatic payment never activated it | automatic payment picks the creature to tap, and re-plans if none is left (CR 601.2g, 118.3) |
| Seam Rip (any "until it leaves" exile) | a creature returning with 0 toughness lived until the next action | state-based actions run again after the returns, before priority (CR 704.3) |

Side effects found by an independent review of those fixes, also fixed:
Tablet-style wider rows no longer replace a row that has no drawback with one
that sacrifices or costs life while another source can pay; "instant or sorcery
spell deals damage" triggers (Blaze Commando, Imodane) still see a spell that has
left the stack; "destroy the rest" (Divine Reckoning, Last One Standing) now
fails closed instead of destroying the chosen creatures. Three upstream payment
tests (`targeted_offer_witness.rs`) were updated because automatic payment now
handles Citanul Stalwart-style tap legs.

Each fix also has rules-level tests beside Phase's own: new files
`auto_payment_mana_ability_choices.rs`, `auto_payment_source_selection.rs`,
`stack_ability_self_target.rs`, `spell_damage_source_triggers.rs`,
`divine_reckoning_destroy_the_rest.rs` and `until_leaves_return_legend_rule.rs`,
and additions to existing files (`kaito_integration.rs`,
`exile_origin_target_acquisition.rs`, `until_source_leaves_cr610_3a.rs` and
others), plus parser tests.

## Open

- Great Hall of the Biblioplex: backing out of a manual payment after its
  pay-1-life mana ability does not give the life back (CR 733.1). Automatic
  payment is right. Test `m23c_backing_out_of_the_refused_payment_refunds_great_halls_life`
  is ignored. Fixing it needs an undo record for mana abilities with life costs
  (a protocol change).
- Judge questions (the tests follow the reading below; confirm before relying
  on them): M08(f), Sage of the Skies' copy when the original spell was
  countered (Phase copies it from last known information); M19(g), Superior
  Spider-Man's reflexive exile under Torpor Orb or Doorkeeper Thrull (the
  engine exiles; not asserted).
- Phase accepts "pay" on an unless-cost the player can't afford as declining.
  The outcome is the same as declining, and the tests assert that outcome.

## Running the tests

From `engine/phase/`:

```
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
  cargo test -p phase-engine --test integration_5 -j 3 -- --test-threads=4 team_matchup
```

The tests load cards from the committed fixture
(`crates/engine/tests/fixtures/integration_cards/`). After a parser change,
regenerate the card data (`./scripts/gen-card-data.sh` in `engine/phase/`), then
refresh, from the repo root, the fixture entries the tests use without
restamping unrelated cards:

```
python3 -I harness/phase/fixture_refresh.py --stale engine/phase/crates/engine/tests/integration/team_matchup_*.rs
```

`FORGE_TEST_FULL_DB=1` loads the full export instead of the fixture.

Card statuses from these tests ("checked" and "fixed") are in the Phase card
report, `harness/card-trust/phase-standard.tsv`.
