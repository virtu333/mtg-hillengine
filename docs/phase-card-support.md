# Phase card support for the meta decks

Phase (vendored at `engine/phase/`, v0.145.0) is the engine for team play. This
note covers the cards in the 16 meta decks (`harness/decks/meta-2026-12-13/`,
230 nonbasic cards) and what we changed in Phase so they work.

Per-card status: `harness/card-trust/phase-standard.tsv`
(rebuild: `python3 -I harness/card-trust/build_phase.py PHASE_DIR`).

## Result

At v0.145.0, 13 of the 230 cards were not fully supported. After this change, 8
are fixed or cleared and 5 are left as known gaps. 9 of 16 decks are now fully
supported; the other 7 each have one or two gap cards (Petrified Hamlet alone
accounts for 4 of them). Standard as a whole went
from 5,019 to 5,030 of 5,473 names supported, and no card lost support.

| Card | Copies | Was | Now |
|---|---|---|---|
| The Theorist, Jace Beleren | 13 | flagged | false alarm, test added |
| Spyglass Siren | 4 | flagged | false alarm, test added |
| Nowhere to Run | 1 | flagged | false alarm, test added |
| Sunspine Lynx | 7 | "Damage can't be prevented" only lasted the turn it resolved | fixed |
| The Ooze | 2 | Mutagens counted the Ooze's counters, not the creature that left | fixed |
| Pyrrhic Strike | 3 SB | "choose both instead" still allowed one mode; modes were asked before blight | fixed |
| Captain Marvel, Earth's Protector | 2 | power-up reduction ignored colored mana in her cost | fixed |
| Case of the Uneaten Feast | 4 | graveyard creatures couldn't be cast after sacrificing the Case | fixed |
| Petrified Hamlet | 8 | any card name can be chosen, not only land names | gap |
| Seasoned Cryomancer | 3 | the stun part after discarding isn't parsed | gap |
| Uldaros Theorix | 2 | "one card of each card type" becomes one card, from any graveyard | gap |
| Arachne, Psionic Weaver | 1 SB | "look at" a hand is done as a reveal (same in two-player) | gap |
| Q, Stacking the Deck | 1 | the granted copy-and-cast ability isn't parsed | gap |

"Flagged" means Phase's census file (`crates/phase-ast/data/confirmed-misparses.toml`,
a model-made list, not human review) marked the card, and a runtime test showed
it plays correctly. We removed those rows.

Petrified Hamlet plays correctly as long as the player names a land. The other
four gaps are parser work.

## Engine changes

Each change is built for the rule, not the card, so other cards gain too.

- **Damage can't be prevented as a static** (CR 615.12): new
  `StaticMode::DamageCantBePrevented { damage }`, read by the prevention check.
  Also fixes Leyline of Punishment, Questing Beast, Frenzied Baloth, Excruciator,
  Malignus and Everlasting Torment, and that line on Kevin and Spider-Punk. Instants that say it
  ("damage can't be prevented this turn") still parse as effects.
- **"For each counter on it" after a creature leaves** (The Ooze): the count
  reads the creature that left, not the trigger's source.
- **"Choose one. If …, choose both instead."** (CR 700.2): the widened count is
  now a minimum as well as a maximum, and a printed optional additional cost
  (blight) is asked before the modes. Affects about ten cards
  (Atlantis Attacks, Hulk Smash!, Prophetic Titan, Widow's Bite, …).
- **Power-up reduction** (CR 702.193b, 118.7b-d): applied from the keyword in the
  engine with the full mana cost, so colored mana reduces colored mana. Fixes
  the power-up class (Aerial Doombot, Jack of Hearts, Volcanic Villain, …).
- **Grants to cards in a graveyard** (CR 611.2c): a resolved "cards in your
  graveyard gain 'You may cast/play this card from your graveyard'" now lets
  those cards be cast or played. Also fixes Kethis, the Hidden Hand.
- **"if you cast him/her"** reads like "if you cast it".

Tests: `crates/engine/tests/integration/team_meta_triage.rs` and
`team_meta_the_theorist_bounce.rs` (14 tests). Five upstream tests that pinned
the old behavior were updated (Questing Beast snapshots, the Kethis and Case
tests in `resolved_restriction_ability_removal.rs` and
`swallow_optional_you_may.rs`).

Checks run: phase-parser unit tests (13,985 pass), engine integration shards
(about 24,400 pass). The engine's own unit-test binary needs more than 15 GB of
RAM to link and was not run here.

## Keeping up with upstream

Phase releases about every two days. These changes live in the vendored copy;
when we update Phase, reapply them from this branch's commit
(`git diff` on `engine/phase/`) and rerun the tests above. Each change is written
to Phase's own standards so it could be offered upstream.

## How to check coverage

```
cd PHASE_DIR && ./scripts/gen-card-data.sh        # ~25 min, release build
python3 -I harness/phase/coverage.py PHASE_DIR harness/data/standard-names-2026-12-01.txt TRK harness/decks/meta-2026-12-13/*.txt
python3 -I harness/card-trust/build_phase.py PHASE_DIR
```
