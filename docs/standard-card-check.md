# Standard card check (2026-12-13)

This check tests Antikythera's rules for every card in the current top Standard decks. The per-card result is in `harness/card-trust/standard.tsv`.

## Method

- **Decks.** I took the 16 most-played archetypes from MTGGoldfish's paper Standard metagame page on 2026-12-13. Together they make up about 80% of the metagame. The lists are in `harness/decks/meta-2026-12-13/`, and each file's header gives its source URL and share. All 16 pass `aky deck-check --format standard --playable`. The lists use 230 distinct nonbasic cards.
- **Scenarios.** I wrote 338 new scenarios in Antikythera's scenario language. They are in `harness/scenarios/standard/`:
  - `lands.scn`: lands.
  - `removal.scn`: removal and discard.
  - `spells.scn`: counterspells, card draw and other spells.
  - `creatures1.scn` and `creatures2.scn`: creatures and other permanents.
  - `interactions.scn`: cross-card interactions likely in these matchups, such as ward against removal, Tidebinder against planeswalkers, landfall with fetches, and copy effects.

  Each card is the subject of at least one scenario, except Llanowar Elves and Hinterland Sanctifier. They have no scenario of their own but act as supporting cards in many.
- **Expected results.** Each scenario's expected result comes from the card's Oracle text, its Scryfall rulings, and the Comprehensive Rules (2025-09-25 text, shipped with Antikythera). When a scenario failed, I checked my expectation against those sources before I counted the failure as an engine bug.
- **Engine versions.** I ran the scenarios, together with the 35 pilot scenarios, on two builds:
  - upstream Antikythera at ee7b1e9a0;
  - the fork, which is upstream plus the nine patches in `harness/patches/`.

  The outputs are in `harness/results/standard-scenarios-*.txt`.

## Results

| Build | Passed | Failed | Skipped |
|---|---|---|---|
| Upstream ee7b1e9a0 | 365 | 5 | 3 |
| Fork (with patches) | 376 | 0 | 0 |

The fork row has three scenarios added after the upstream run (L68, L68b and K45b, for bugs 5 and 6 below). The 5 upstream failures come from two engine bugs, and the patches fix both. In the upstream run I35b was still skipped as a disputed ruling; upstream fails it once the judge's ruling is the expected result, and patch 0003 fixes that. The 2 upstream skips (L62, K91) are for a third bug, restricted activated mana; patch 0005 fixes it (0006 fixes problems review found in 0005) and the fork now runs and passes both.

The patches don't break anything else in the fork:

- Antikythera's own scenario corpus passes in full: 26,851 passed, 0 failed, 1 skipped, including the engine scenarios the patches add (that skip comes from upstream).
- The Oracle round-trip gate gives 25,506 matches and 0 mismatches.
- `cargo test` for antikythera-core and antikythera-scenario passes.

Per-card status for the 230 cards:

| Status | Cards | Meaning |
|---|---|---|
| verified | 223 | Scenarios named after the card pass on upstream and the fork. |
| tested | 2 | The card only appears as a supporting card in passing scenarios (Llanowar Elves, Hinterland Sanctifier). |
| fixed-in-fork | 5 | Wrong on upstream, right with the patches: Springleaf Drum, Gene Pollinator, Kaito, Bane of Nightmares (three bugs), Great Hall of the Biblioplex, Tablet of Discovery. |
| known-bug | 0 | |

The TSV also lists, for each card, the decks that play it, our scenario ids, and how many upstream scenarios name it. 68 of the 230 cards had no upstream scenario before this check.

To rebuild the TSV after a new run: `python3 harness/card-trust/build.py`.

## Engine bugs

1. **Payment ignored mana abilities that tap another permanent** (fixed in patch 0002).
   - Cards: Springleaf Drum ("{T}, Tap an untapped creature you control") and Gene Pollinator.
   - The payment planner excluded these abilities, so a spell that needed that mana was never offered. Activating the ability by hand also sacrificed the source, because the planner treated any sacrifice-style cost as "sacrifice this".
   - The fix taps up to three candidate permanents, preferring those that make no mana themselves, and never taps one permanent twice. Patch 0004 lets two copies (two Drums, or two Pollinators) pay for one spell together; before it, the second copy was never used.
   - The patch adds 5 engine scenarios in `scenarios/m5/tap-other-for-mana.scn`.
2. **Kaito, Bane of Nightmares stayed a planeswalker on his turn** (fixed in patch 0001).
   - The card text said "add type creature". The Oracle text and the ruling say he stops being a planeswalker while he is a creature, so damage to him on his turn doesn't remove loyalty.
   - The fix changes the definition to "set type creature" and updates the renderer so the round-trip gate still matches.
   - One upstream scenario asserted the old behaviour. The patch corrects it and adds a combat damage case.
3. **Payment ignored restricted activated mana** (fixed in patch 0005).
   - Cards: Great Hall of the Biblioplex's any-color ability, Tablet of Discovery's RR ability, and Hydro Channeler (not in these decks or in Antikythera's card pool).
   - All three make mana that can only be spent on instants and sorceries. The payment planner gave up on any mana ability whose mana is restricted (`Effect::SpendOnly`), so a bot never saw a spell as castable when only this mana would pay for it, and automatic payment never used it. This mattered for the 4c-control, Dimir control and Izzet decks.
   - The fix tells the planner what the payment is for. Every check and payment for casting a spell passes the spell along, and the planner then offers a restricted ability only when `spend_allowed` (the same CR 106.6 test as restricted lands and pool mana) allows that spell. Creature spells, activated abilities and other payments never get the mana. Its mana pays only the spell's cost, never another mana ability's cost. Other costs, such as Great Hall's 1 life, are paid as for any planned ability, and the source isn't sacrificed. Restricted mana the plan doesn't spend goes into the restricted pool.
   - The planner still tries plain sources first and the cheapest activations first, so Great Hall pays life only when nothing free would pay.
   - The same change lets payment use granted restricted abilities too, such as Clement, the Worrywort's Frogs, for creature spells.
   - Random-agent matches turned up one more case: a harmonize offer that taps a creature still counted that creature's own mana abilities, so the spell was offered and payment then failed. Payment can now use Great Hall once it is a creature, which exposed this. The offer now leaves out the tapped creature's mana abilities, which also fixes the same problem for unrestricted ones, such as Palladium Myr.
   - The patch adds 11 engine scenarios in `scenarios/m5/restricted-activated-mana.scn` and one in `scenarios/m5/harmonize.scn`. L62 and K91 now run without a skip and assert the automatic payment. L62b and K91b still check that activating by hand works.
   - Still open: restricted activated mana isn't used automatically for activated abilities, foretell or special actions, even where the restriction allows them. Nothing in these decks needs that.
   - Patch 0006 fixes what review and random-agent matches found in 0005. A mana value or {X} restriction (Troyan, Gutsy Explorer) judged the card rather than the face cast, so a face-down Hooded Hydra, an adventure or a split half was offered and payment then panicked. The offer checked a spell's own life cost and Great Hall's 1 life separately against the whole life total (Bitter Triumph at 3 life; Starting Town had the same older bug). Elfhame Druid's kicker mana was judged differently depending on whether other restricted mana was in play. Springleaf Drum could tap the creature whose own {T} ability was being paid for (an older bug from 0002). It adds 15 engine scenarios. In 20,000 random-agent matches over the reviewer's five deck pairings, faults dropped from 104 to 3; greedy agents stayed at 7. All 10 left are an older bug, which patch 0007 fixes: Think Twice milled by Tablet of Discovery is offered for its mana cost and cast with flashback.

4. **Kaito kept hexproof under a later "loses all abilities"** (fixed in patch 0003).
   - On his turn Kaito is a 3/4 creature with hexproof. If Tishana's Tidebinder then counters his ability, he loses all abilities.
   - The team's judge ruled on 2026-12-13 that he loses hexproof but stays a creature.
   - The engine treated Kaito's effect as depending on Tidebinder's in layer 6, so it applied Kaito's hexproof last. Under CR 613.6 his effect has already started in layer 4, so it keeps applying and has no such dependency. The two effects then apply in timestamp order, and Tidebinder's later effect removes hexproof.
   - The patch adds an engine scenario to `scenarios/m5/tallies18.scn`, and I35b now asserts the ruling.

5. **Crashes random and greedy agents found** (fixed in patch 0007).
   - A graveyard card with its own flashback that "You may play that card this turn" covers (Think Twice milled by Tablet of Discovery) was offered for its mana cost and always cast with flashback, so payment panicked. Cast by the permission it now costs its mana cost and goes to the graveyard (CR 601.3); flashback is offered beside it as a separate choice when it can be paid (CR 702.34a).
   - Harmonize with {X} (Nature's Rhythm tapping Troyan, Gutsy Explorer) offered an X that counted the tapped creature's own mana.
   - Ninjutsu putting Kaito, Bane of Nightmares onto the battlefield beside another Kaito asked the legend rule's question with no snapshot to replay, and the game crashed.
   - The patch adds 9 engine scenarios. In 40,000 matches over the reviewer's five deck pairings (random and greedy agents), faults dropped from 10 to 0. In 204,000 matches over the 17 decks in `harness/decks/meta-2026-12-14/` (each deck against the next three, 2,000 matches per pairing for each agent), faults dropped from 477 (all the Kaito crash, random agents) to 0.
   - Patch 0008, from review: a card cast by such a permission no longer uses up another graveyard permission that covers it too (Muldrotha, the Gravetide; The Tomb of Aclazotz). In the scenario runner, `from graveyard flashback` on a card a permission covers now always means the flashback choice.

6. **Payment took mana sources first come, first served** (fixed in patch 0009).
   - The first source that could pay a symbol took it. {W}{U} for No More Lies from Hallowed Fountain and Sacred Foundry was refused in one land order, because Hallowed Fountain paid {W} and Sacred Foundry can't pay {U} (L68; L68b is the order that worked). Generic mana could also tap the one land a card in hand needed. The simulator's pilots ran into this often: after paying for one spell they could no longer cast the instant they were holding.
   - Coloured symbols are now matched to sources exactly. Among plain lands the payment then leaves the ones the other cards in hand need, by an exact test of which of them stay castable.
   - An independent review found that the first version of the hand preference reached too far, and those cases are fixed and are scenarios now: restricted sources and restricted floating mana (Cavern of Souls, Ancient Ziggurat), creatures and convoke or delve helpers, "mana spent" riders (Treasure for Hired Hexblade, snow mana for Berg Strider), and a land under Chromatic Lantern.
   - The patch adds 25 engine scenarios in `scenarios/m5/payment-color-matching.scn`; 7 fail without it and the rest guard the old behaviour. One scenario of patch 0007 (`mill-and-play.scn`, "Tablet: flashback unpayable ...") depended on the old order tapping the last Mountain and has a setup that holds under either order.

## Known gaps left open

- Turning a face-down legendary creature face up beside another permanent of that name panics in the legend rule (found in review of patch 0009; listed in the engine's `KNOWN-ISSUES.md`). No morph cards are in these decks.

- Kaito on his turn keeps the planeswalker subtype Kaito while he is a creature. CR 205.1a says it should go with the planeswalker type. Nothing in these decks cares about it.
- The tap-another payment picks a creature that makes no mana before one that does, so it may tap a good attacker before a mana Elf.

## Judge rulings

- **I35b. Kaito under Tishana's Tidebinder** (ruled 2026-12-13): Kaito stays a creature and loses hexproof. Patch 0003 makes the engine agree.

## Triage

About 22 scenario failures turned out to be my mistakes, not engine bugs. In the pilot, 2 of the first 4 failures were wrong expectations, and the share here was higher. The causes:

- **Scenario syntax:** ability numbering, which step a discard happens in, how a choice is written.
- **Game state:** a creature was still summoning sick, or I set up the wrong mana or life total.
- **Rules details I had wrong:**
  - Sear can't target players.
  - Headliner counts the creatures at resolution, not counting itself.
  - Surrak's trigger doesn't see a creature that is still on the stack.
  - Leatherhead enters with hexproof.
  - Ward made the opponent's removal unpayable.
  - The Royal Role token is named "Royal".
  - Long River's Pull promises the gift automatically when only the gifted mode has a target.

Each of these was checked against the card text, the rulings, or the Comprehensive Rules before I fixed the scenario.

## Upstream reports (drafts)

This session can't open issues outside our repository. These are ready to file on Epistemic-Technology/Antikythera:

1. **Payment skips "{T}, Tap an untapped creature you control: Add one mana of any color."** Springleaf Drum and Gene Pollinator are never used by automatic payment, and activating them by hand sacrifices the source. A fix is in `harness/patches/0002-*.patch` and `0004-*.patch`.
2. **Kaito, Bane of Nightmares should stop being a planeswalker on his turn.** See the Scryfall ruling. The definition uses "add type creature" where it needs "set type creature". A fix is in `harness/patches/0001-*.patch`.
3. **An effect that has started in an earlier layer shouldn't depend on a later "loses all abilities" (CR 613.6).** Kaito, Bane of Nightmares keeps hexproof under Tishana's Tidebinder on his turn. A fix is in `harness/patches/0003-*.patch`.
4. **Automatic payment doesn't use restricted activated mana** (Great Hall of the Biblioplex, Tablet of Discovery, Hydro Channeler). A fix is in `harness/patches/0005-*.patch` and `0006-*.patch`.
5. **Crashes: a graveyard card with flashback cast by a play permission, harmonize with {X}, and ninjutsu meeting the legend rule.** A fix is in `harness/patches/0007-*.patch`.
6. **Automatic payment takes mana sources in battlefield order.** {W}{U} from Hallowed Fountain and Sacred Foundry is refused when Hallowed Fountain is listed first, and generic mana can tap the only land that makes a colour the hand needs. A fix is in `harness/patches/0009-*.patch`.

## Where the fixes land

The patches apply to the vendored engine on the match-structure branch with `git am --directory=engine/antikythera harness/patches/*.patch`. Patches 0001-0004 are applied to `engine/antikythera` in this PR, after the vendoring PR merged. Patches 0005 to 0009 are applied to `engine/antikythera` too.
