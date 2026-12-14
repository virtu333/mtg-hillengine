# Phase card support for the meta decks

Phase (vendored at `engine/phase/`, v0.145.0) is the engine for team play. This
note covers the cards in the 16 meta decks (`harness/decks/meta-2026-12-13/`,
230 nonbasic cards) and what we changed in Phase so they work.

Per-card status: `harness/card-trust/phase-standard.tsv`
(rebuild: `python3 -I harness/card-trust/build_phase.py PHASE_DIR`).

## Result

At v0.145.0, 13 of the 230 cards were not fully supported. After three rounds
of fixes (PR #12, #19, then Q), 11 are fixed or cleared and 2 are left as known
gaps. 11 of 16 decks are now fully supported; the other 5 each have one gap
card (Petrified Hamlet in 4, Arachne in 1). Standard as a whole went from 5,019
to 5,033 of 5,473 names supported, and no card lost support.

| Card | Copies | Was | Now |
|---|---|---|---|
| The Theorist, Jace Beleren | 13 | flagged | false alarm, test added |
| Spyglass Siren | 4 | flagged | false alarm, test added |
| Nowhere to Run | 1 | flagged | false alarm, test added |
| Sunspine Lynx | 7 | "Damage can't be prevented" only lasted the turn it resolved | fixed |
| The Ooze | 2 | Mutagens counted the Ooze's counters, not the creature that left | fixed |
| Pyrrhic Strike | 3 SB | "choose both instead" still allowed one mode; modes were asked before blight; blight was offered even when both modes couldn't be chosen | fixed |
| Captain Marvel, Earth's Protector | 2 | power-up reduction ignored colored mana in her cost | fixed |
| Case of the Uneaten Feast | 4 | graveyard creatures couldn't be cast after sacrificing the Case | fixed |
| Petrified Hamlet | 8 | any card name can be chosen, not only land names | gap |
| Seasoned Cryomancer | 3 | the stun part after discarding wasn't parsed | fixed (follow-up) |
| Uldaros Theorix | 2 | "one card of each card type" became one card, and the copy cast wasn't parsed | fixed (follow-up) |
| Arachne, Psionic Weaver | 1 SB | "look at" a hand is done as a reveal (same in two-player) | gap |
| Q, Stacking the Deck | 1 | the granted copy-and-cast ability wasn't parsed or usable | fixed (Q PR) |

"Flagged" means Phase's census file (`crates/phase-ast/data/confirmed-misparses.toml`,
a model-made list, not human review) marked the card, and a runtime test showed
it plays correctly. We removed those rows.

Petrified Hamlet plays correctly as long as the player names a land. Arachne
plays the same in two-player games.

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

## Follow-up: Cryomancer, Uldaros, Pyrrhic Strike

- **"When you discard one or more nonland cards this way, tap up to that many
  target creatures ..."** (Seasoned Cryomancer, CR 603.12): the reflexive clause
  keeps its own target, and "that many" counts only the cards matching the
  gate (the nonland discards), not every discard.
- **"Up to one target card of each card type"** (Uldaros Theorix, CR 115.1,
  601.2c): new target-set rule `TargetSelectionConstraint::OnePerCardType`. The
  chosen cards must be assignable to distinct card types (a card with two types
  covers either). Up to one per card type, so the count is no longer capped at
  one.
- **"You may cast any number of spells with total mana value N or less from
  among the copies"** (Uldaros, CR 707.12, 608.2d): `CastCopyOfCard` takes an
  optional whole-set `constraint`, used by the choice of which copies to cast.
  Permanent copies resolve as tokens.
- **Optional cost that forces "choose both"** (Pyrrhic Strike, CR 601.2b-c,
  700.2): the blight isn't offered when paying it would leave no legal mode
  selection (for example, no artifact or enchantment to destroy). Found by the
  outside review.

Grime Gorger ("exile up to one card of each card type from defending player's
graveyard", not in Standard) also gets the one-per-type rule, but its count is
still one card; widening the untargeted form is left for later.

## Q, Stacking the Deck

Q's exiled card gains "Exile a card from your hand: Create a copy of this card.
You may cast the copy. Activate only during your turn and only if this card is
exiled." Three engine pieces were added:

- **The grant lasts** (CR 611.2a): Phase ends grants with no stated duration at
  end of turn (its known task #129). A grant of activated abilities that only
  work in exile is now permanent; it ends when the card leaves exile (CR 400.7).
- **Abilities granted to a card in exile can be activated** (CR 113.6b): read
  from the live effect that names the card, offered from exile, only if the
  ability says it works there.
- **Paid copy cast** (CR 707.12, 601.2f): "Create a copy of this card. You may
  cast the copy." becomes `CastCopyOfCard { cost: SelfManaCost }`. The copy is
  made in exile and offered as a cast that pays its mana cost; a copy not cast
  ceases to exist (CR 704.5e). Phase's other copy casts are still free.

Two coverage checks (the "activate only during" and "you may" detectors) now
look inside granted abilities, so Q is counted as supported.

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
