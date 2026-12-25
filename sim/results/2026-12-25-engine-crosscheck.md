# The two rules engines checked against each other (2026-12-25)

Phase (the team table) and Antikythera (the simulator) were run on the same cards and the same games. Where they disagreed, the card text and the rules decided which was right.

## Summary

- **The four decks added by the Dec 21 meta refresh work on both engines.** Gruul Leyline Aggro, 4c Reanimator, Izzet Aggro and Jeskai Momo play 96 different cards, 30 of them new to our tests. Phase parses all 96 in full. 49 Phase behavior tests (`team_matchup_meta_refresh.rs`) and 20 Antikythera scenarios (`m5/meta-refresh-decks.scn`) play the 30 new ones; none showed a card bug.
- **504 Phase bot games over all 24 Standard decks** (126 matchups, 4 games each) gave 24,759 positions. Antikythera set up 16,228 of them. At 9,649 decisions where both engines stood on the same board they offered the same plays in 9,209 (95.4%).
- **Three rules bugs found and fixed, each with a regression test:**
  1. Antikythera: a permanent whose mana ability asks for a colour (every Restless land) could not use its own mana for its own ability, even when the ability's cost does not tap it. 
  2. Phase: a kicker spell whose kicked text reuses the base target (Firebending Lesson, "5 damage to that creature instead"; the same shape as Burst Lightning and about 20 more cards) was offered and castable with no legal target.
  3. Antikythera: one spell that targets the same permanent twice (Jeskai Revelation returning and damaging one creature) paid ward twice. Reported from the hand-played games of the calibration work.
- **One Phase gap found and left open:** a creature cannot be tapped for Springleaf Drum to pay for its own ability when that ability's cost does not tap it (Spectacular Spider-Man with no other creature). The automatic payment always keeps the ability's source untapped. Seen in 3 of 9,649 decisions; the fix is in the shared payment planner and needs its own change.
- Everything else that differed is board state a saved position cannot carry (below), not a rules difference.

## What was run

| Step | Tool | Result |
|---|---|---|
| Card data scan, 4 new decks | Phase card data | 96 cards, none with an unimplemented part |
| New cards on Phase | `cargo test -p phase-engine --test integration_5 team_matchup_meta_refresh` | 49 passed |
| New cards on Antikythera | `aky scenario scenarios/m5/meta-refresh-decks.scn` | 20 passed |
| Bot games | `phase-bot-games`, bot `Medium+read=standard`, 24 lists from the workspace | 504 games, all finished |
| Positions | `phase-decisions --positions`, `hillsim import-positions --tag` | 24,759 exported, 16,228 kept |

## Offered plays that differed (472 plays at 440 of 9,649 decisions)

| Count | Difference | Why |
|---|---|---|
| 107 | table offers Slickshot Show-Off's ability | plotted card in exile |
| 142 | table offers Starfield Shepherd, Quantum Riddler, Haliya, Nova Hellkite, Mightform Harmonizer | warped card castable from exile |
| 68 | table offers Callous Sell-Sword, Hearth Elemental, Scalding Viper | adventure half is named by the card |
| 38 | table offers Firebending Lesson | **Phase bug**, fixed |
| 33 | table offers Case of the Uneaten Feast | solved Case |
| 22 | simulator offers Greasewrench Goblin, Jace, Ral, Cool but Rude, Kaito | exhausted ability, used loyalty ability, class level |
| 12 | table offers Requiting Hex, Dream Beavers, Spyglass Siren | a land that entered this turn (Hidden Lair) |
| 10 | table offers lands and spells not in hand | Tablet of Discovery's milled card, a card given flashback |
| 7 | table offers Hired Claw | "an opponent lost life this turn" |
| 3 | table offers Captain Marvel's power-up | "entered this turn" cost reduction |
| 3 | simulator offers Spectacular Spider-Man | **Phase gap** (Springleaf Drum, above) |

Checked and not a bug: Requiting Hex needs a creature of mana value 2 or less on both engines; paying 2 life at 2 life (Lunar Convocation) is legal on both.

## Creature sizes that differed (3,619 of 20,132 boards)

All are effects the position format does not record: lands turned into creatures (Great Hall of the Biblioplex, Soulstone Sanctuary, Restless lands, earthbent Forests and Plains: about 2,200), an Overlord cast for its impending cost (424), until-end-of-turn pumps (Momo, Slickshot Show-Off, Mightform Harmonizer, Emberheart Challenger), Kaito's emblems, and Ardyn's 5/5 token copies. One game put an Aura on the other seat's creature of the same name; that is the importer's host-by-name limit.

## The fixes

- **Antikythera, own mana** (`engine/casting.rs`, `ability_mana.rs`, `card.rs`): the source of an ability is left out of its payment only when the cost taps, sacrifices or exiles it (`Cost::spends_source`). The independent review found the first version let Tinder Wall be sacrificed once for mana and again for its own cost; fixed. Scenarios: `m5/own-mana-for-own-ability.scn` (10).
- **Antikythera, targeted once** (`engine/casting.rs`): one "becomes the target" event for each object and each player a spell or ability targets. Scenarios: `m5/targeted-once.scn` (2).
- **Phase, kicker target** (`game/ability_utils.rs`): the castability fallback for paid "instead" costs now asks, for kicker as it already did for other additional costs, that the kicked text declares a target of its own. Tests: Firebending Lesson with and without a creature, kicked and unkicked. Shards `integration_3`, `_4`, `_5` (16,020 tests), the kicker tests of the main shard and of the engine library pass.

- **Antikythera, restricted mana in the pool** (`engine/ability_mana.rs`): with Tablet of Discovery's restricted mana floating, a spell that also needed a mana ability with a cost (Great Hall of the Biblioplex's pay-1-life mana) was not offered. From the hand-played games of the calibration work. Scenarios: `m5/restricted-pool-with-ability-mana.scn` (4).
- **Antikythera, automatic payment** (`engine/ability_mana.rs`, `engine/casting.rs`): Tablet of Discovery's "{T}: Add {R}{R}" paid one symbol and a land was tapped for the other. Payment now uses a tap-only ability that adds two or more mana when that taps fewer permanents. What is payable does not change. A second independent review found two bugs in the first version (a "spend only mana from creatures" spell paid by Sol Ring, a mana creature counted as convoking); both fixed and kept as scenarios. Scenarios: `m5/fewer-taps-payment.scn` (6).

- **Antikythera, payment choices** (`engine/casting.rs`, `engine/ability_mana.rs`): converge counts a colour that only Great Hall's pay-1-life mana makes, short of the last life; a converge payment still spares colours for the cards in hand; creatures and animated lands are the last sources tapped; a Treasure is not sacrificed for a colour a Restless land makes. A third independent review found four problems (a creature-mana-only spell paid by a land, a Treasure-mana spell losing its bonus, a second sacrifice source defeating the saving, converge sacrificing a creature); all fixed and kept as scenarios. Scenarios: `m5/payment-choices.scn` (11).
- Measured by the calibration thread on 3,000 spell-versus-creature games, changes up to the Tablet payment: spell side 41.53% to 42.10% (+0.57 ± 0.41), all of it 4c Control (+3.6 points on 500 games).

Whole Antikythera scenario corpus after the fixes 26,918 passed, 0 failed. `harness/scenarios/standard`: 341 passed. Antikythera's and hillsim's own tests pass.

## Open

- Phase: Springleaf Drum tapping the source of the ability it pays for (above).
- Phase: Fight with Fire's kicked half is read as the base target, so kicked it cannot go to a player (found by the review; a parser matter).
- Antikythera: after a target is changed, every target of the spell is announced again, so ward on a target that stayed could trigger again (found by the review; not probed).
- Antikythera automatic payment, not changed here: which creature Springleaf Drum taps, and colour sparing for lands that are not plain sources (Restless lands). A third review's open question: converge pays life down to 1 for extra colours.
- The position format: plot, warp, adventure halves, solved Cases, used abilities, permanents that entered this turn, animated lands, impending. These account for nearly all remaining differences and hide whatever rules differences sit behind them.

Scripts, deck lists and tallies: `/mnt/project-files/sim/engine-crosscheck/2026-12-25/`.
