# Phase card support for the Modern gauntlet

Modern is not enabled in the workspace or the game client. This is groundwork
(M5 in the Modern spec): a dated gauntlet, a per-card report, and engine fixes
for the cards those decks need.

## Gauntlet

`workspace/seed/modern-meta.json` (id `modern-meta-2026-12-14`, format
`modern`) lists 14 decks, about 74% of the field by MTGGoldfish's 30-day
metagame shares (1,447 decks, fetched Dec 14). Each deck is the list
MTGGoldfish features for the archetype, a real Modern Challenge finish from
Dec 1-13; the manifest records event, placement, date, URLs and a digest of
each list. Files are in `workspace/seed/modern/`.

Refresh: `python3 -I harness/gauntlet/fetch_modern.py` (rewrites the lists and
the manifest), then rebuild the card report.

The workspace only seeds `standard-meta.json`, so this manifest is inert until
Modern is turned on (M2 makes the importer read it).

| Wave | Deck | Share | List |
|---|---|---|---|
| 1 | Boros Energy | 14.4% | Challenge 32, Dec 8, 1st |
| 1 | Affinity | 8.1% | Challenge 16, Dec 12, 1st |
| 2 | Izzet Prowess | 4.6% | Challenge 32, Dec 3, 2nd |
| 2 | Rakdos Midrange | 6.0% | Challenge 32, Dec 2, 1st |
| 3 | Dimir Frog | 4.6% | Challenge 32, Dec 5, 1st |
| 3 | Amulet Titan | 5.1% | Challenge 32, Dec 12, 1st |
| 3 | Eldrazi Tron | 4.0% | Challenge 32, Dec 6, 3rd |
| 3 | Ruby Storm | 6.1% | Challenge 32, Dec 8, 2nd |
| 4 | Esper Blink | 5.5% | Challenge 32, Dec 11, 1st |
| 4 | Goryo's Vengeance | 3.7% | Challenge 32, Dec 13, 1st |
| 4 | Grixis Reanimator | 3.1% | Challenge 16, Dec 1, 1st |
| 4 | Living End | 3.0% | Challenge 32, Dec 12, 1st |
| 4 | Jeskai Energy | 2.9% | Challenge 32, Dec 8, 6th |
| 4 | Neobrand | 2.6% | Challenge 16, Dec 1, 2nd |

Waves are the order to make decks playable: the two biggest decks first, then
the next two, then the rest.

## Card report

`harness/card-trust/build_phase.py` now builds one report per format from that
format's manifest: `phase-standard.{tsv,json}` and `phase-modern.{tsv,json}`.

```
python3 -I harness/card-trust/build_phase.py PHASE_DIR             # all formats
python3 -I harness/card-trust/build_phase.py --format modern PHASE_DIR
python3 -I harness/card-trust/build_phase.py --check               # CI: fails when stale
```

The JSON records the manifest id and deck digest, the Phase version and git
tree, the MTGJSON version, and SHA-256 digests of Phase's card-data and
coverage-data exports, so a report can be tied to the exact build it came from.
`--check` fails when a manifest or deck list changed without a rebuild, and
warns when the Phase tree has changed since.

New TSV columns: `copies` (main+sideboard across the manifest), `legal` (the
card's legality in that format), `wave` (earliest wave using it) and `sim`
(whether Antikythera, the simulation engine, declares the card; shown only).

## Result

Of 272 nonbasic cards in the 14 decks, 256 were supported by Phase v0.145.0
as vendored. This round fixes 4 and clears 2 false alarms, leaving 10 gaps.
5 of 14 decks are now fully supported (Izzet Prowess, Dimir Frog, Eldrazi
Tron, Goryo's Vengeance, Living End); before, 4 were. Across all cards, Modern
went from 21,378 to 21,384 supported names and Standard from 5,285 to 5,286.
Card data was regenerated and diffed against the previous export: only the 9
cards named here changed, and none lost support.

## Census flags in wave 1 and 2 decks

| Card | Deck | Was | Now |
|---|---|---|---|
| Galvanic Discharge | Boros Energy (4), Jeskai Energy (4) | dealt the damage to itself | fixed |
| Sanctifier en-Vec | Boros Energy SB, Esper Blink SB, Jeskai Energy SB | exiled every card headed to a graveyard, any color | fixed |
| Violent Urge | Izzet Prowess (3) | flagged (delirium check) | false alarm, test added |
| Ob Nixilis, the Adversary | Rakdos Midrange SB | flagged (casualty X) | false alarm, test added |
| Nethergoyf | Rakdos Midrange (4) | escape's "exile cards with two or more card types among them" isn't paid | gap (plan below) |
| Obsidian Charmaw | Boros Energy SB, Rakdos Midrange SB | cost reduction ignores "could produce {C}" | gap (plan below) |
| Damping Sphere | Affinity SB, Esper Blink SB, Grixis Reanimator SB | not supported (lands making two or more mana) | gap (plan below) |

Tests: `engine/phase/crates/engine/tests/integration/modern_meta_triage.rs`
(integration_4), plus parser tests.

## Engine changes

- **"That creature/permanent" after clauses with no object of their own**
  (CR 608.2c). In "Choose target creature. You get {E}{E}{E}, then you may pay
  any amount of {E}. ~ deals that much damage to that permanent," the energy
  clauses hid the chosen target, and "that permanent" fell back to the damage
  source. When a spell declared exactly one target, the recipient now binds to
  it. Also fixes Harnessed Lightning, Judge Unworthy, and the "each creature
  you control deals damage equal to its power to that creature" cards
  Moonlight Hunt, Kamahl's Will and The Bears of Littjara.
- **Graveyard redirects with a color and a list of object kinds**
  (CR 614.1a, 105.2). "If a black or red permanent, spell, or card not on the
  battlefield would be put into a graveyard" lost the colors and the kinds, so
  Sanctifier en-Vec acted as a colorless Rest in Peace. The subject is now
  parsed as a color disjunction over a list of kinds (permanent on the
  battlefield, spell on the stack, card in any other zone).

## Gaps left

| Card | Deck | Wave | Problem |
|---|---|---|---|
| Obsidian Charmaw | Boros Energy SB, Rakdos Midrange SB | 1 | costs {1} less per land "that could produce {C}" isn't checked |
| Damping Sphere | Affinity SB, Esper Blink SB, Grixis Reanimator SB | 1 | "a land that taps for two or more mana produces {C} instead" needs mana production as one event |
| Nethergoyf | Rakdos Midrange | 2 | escape's "four or more card types among them" exile cost isn't paid |
| The Wandering Minstrel | Amulet Titan SB | 3 | census: wrong object |
| Wish | Ruby Storm | 3 | "you may play a card you own from outside the game" isn't supported |
| Atraxa, Grand Unifier | Neobrand | 4 | census: wrong object |
| Neoform | Neobrand | 4 | census: missing effect |
| Planar Genesis | Neobrand | 4 | "if you don't [put a land onto the battlefield], put a card from among them into your hand" isn't parsed |
| Sanctum Prelate | Jeskai Energy SB | 4 | the lock on spells with the chosen mana value isn't fully parsed |
| Surgical Extraction | Grixis Reanimator SB | 4 | census: target wrong |

Wave 1 and 2 gaps come next: Nethergoyf (a set-measure exile cost, which also
fixes The Capitoline Triad) and Obsidian Charmaw (a "could produce" land
filter, which also fixes Break the Ice). Damping Sphere needs a larger change
to how mana production is replaced.
