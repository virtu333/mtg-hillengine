# Fixes from the Opus 5.6 review of the simulator (2026-12-22)

Exploratory. A review of hillsim on 2026-12-21 found cards the pilot misreads, a headline that compared unlike numbers, discards made from the wrong hand, a biased card-choice model, and spells turned down for a badly picked target. Dave chose to fix those five together and score the result once.

## Summary

- **The spell decks win about three more games in a hundred against the creature decks**: 37.4% to 40.4% of 6,000 games (+3.0, range +1.7 to +4.3), and 38.5% to 41.2% on 6,000 games from new deals (+2.8, +1.0 to +4.5). Earlier rounds of pilot changes moved this number by a point or less.
- **Most of it is Azorius Momo** (+8.8 and +9.2), which has four Daydream that the rules never cast. 4c Control gains about 3.5 points on both sets of deals, Prowess and Reanimator 2 to 3. Dimir Midrange (+0.6, −1.6) and Spellementals (+0.3, +0.7) do not move.
- **The gap to the public data is still large, and larger than we wrote before.** As matches, weighted like the public ones, the spell side goes from 24.5% to 27.3% (first deals) and from 27.1% to 30.4% (new deals). Public: 48.1% over 60 days, 53.9% over 30. The simulator's matchup rates stay out of deck choice.
- **The held-out decks were scored once: closer than the last score, still far from passing.** Their gap to the public matchup rates is 21.6 points over 60 days and 19.7 over 30. The last held-out score (2026-12-15) was 24.2 and 21.9. That run predates later engine and pilot changes and these fixes were not run against a held-out "before", so the difference is not a measured effect of this round.

## What changed

**Cards the rules misread** (`src/profile.rs`, `src/policy.rs`). The pilot files a card by phrases in its text.

| Card | Was read as | Now |
| --- | --- | --- |
| Daydream | removal ("exile target creature"), aimed at the opponent, never cast | a blink of one of ours with an entering trigger or a warp, after combat if it could attack |
| Sheltered by Ghosts, Meltstrider's Resolve | removal whose target is our own creature, never cast | worth what their entering trigger removes; a fight is worth what the fight does |
| Strategic Betrayal | removal with no target, almost never cast | the least creature the opponent has, or the biggest where the text says so |
| Flow State | a graveyard card, never cast | a draw spell |
| Flashback | a graveyard card, never cast | as good as the best spell in the graveyard there is mana and colour left for |
| Spider-Sense | a counterspell that ignores triggered abilities | also answers a trigger aimed at our side |
| Theorix Charm and other modal spells | all their modes at once | each mode on its own; the mode used is the one it was cast for |
| Stoke Genius | a draw spell at any time | only with a hand smaller than what it draws |

`hillsim uncast DECK...` lists what the rules never cast, in a few seconds. On the 11 development decks two entries are left: Grove's Bounty (Elusive Otter's other half, green in a blue-red deck) and Stoke Genius, which the rules now rarely want.

**Discards after a draw** (`src/cards.rs`, `after_draw`). For "draw two cards, then discard a card" the engine asks from the state before the draw. The pilot counted its lands from the old hand and the model did not choose at all. Both now see the hand as it is.

**Card-choice model** (`analysis/fit_strat.py`, `src/strat_weights.tsv`). Fitted again on 6,600 games with a constant for each matchup. Before, an input took on how the decks that have it do.

| Input | Shipped before | Now |
| --- | --- | --- |
| my graveyard's worth | −0.20 | +0.27 |
| my card draw in hand | −0.14 | +0.12 |
| my removal without a target | −0.59 | −0.25 |

**Targets** (`src/search.rs`). A play is weighed with up to three other targets, modes, X or kicker answers than the policy's, and keeps the one it was picked for. `skilled-noS` turns this off.

**The headline** (`analysis/sides.py`). It now prints the spell side's match rate, weighted by the public number of matches, beside the public rate over the same pairings, and keeps the plain game rate for comparing pilots. Earlier pages carry a note.

## Calibration

All 17 decks, game 1, 100 games a pairing, final sources. Cells with 20 or more public matches. A pass needs an extra error of 7 or less, a corrected slope of 0.5 or more and the favourite right in 70% of clear cells.

| Decks | Public data | Gap | Extra error | Calling every cell even | Corrected slope | Favourite right |
| --- | --- | --- | --- | --- | --- | --- |
| development | 60 days | 18.2 | 20.1 | 7.0 | 0.14 | 10 of 11 |
| development | 30 days | 15.3 | 17.6 | 9.9 | 0.16 | 2 of 3 |
| held out | 60 days | 21.6 | 23.4 | 8.4 | 0.04 | 6 of 8 |
| held out | 30 days | 19.7 | 20.4 | 10.9 | 0.21 | 3 of 3 |

Calling every matchup even is still closer to the public data than the simulator is, in all four rows. Before and after can be compared on the 30 spell-against-creature pairings of the first deals: the extra error there goes from 24.7 to 23.1 points over 60 days (21 cells) and from 32.2 to 28.4 over 30 (8 cells). The main cause is still not found.

## Test positions

`hillsim positions positions --seeds 100`: 85% of seeds before and after. One position is new for the pilot (Stock Up takes the Sear that Tablet's mana still casts: 0 to 94 of 100) and one is lost (scry away removal that does nothing on this board: 95 to 0). Both come from the refitted model: removal without a target counts less against a hand than it did, and in that position it now stays on top. The other 88 are within noise.

## Review

A reviewer was given the commit and no conclusions. It reported eight findings, most reproduced on a scenario. All were fixed before the numbers above were played, those in the pilot's play with a test each:

- Meltstrider's Resolve sent a 1/1 to fight a 6/6. Fights are now scored as fights.
- Flashback was cast on a spell there was no mana or colour left for.
- A play picked for one target was asked for it again and could get another. The answer is now kept.
- A modal spell could be cast for one mode and used for another (Defend the Rider made a token when cast to save a creature).
- A blink cost an attack or dropped our own Aura.
- "Draw three cards, then discard one of them" threw away the rest of the hand in the pilot's copy.
- Charms that can answer something were spent on their own turn for a card.
- The README described a refit that was not in yet.

Not handled: effects that stop entering triggers (Torpor Orb), and which land pays for Flashback, so its target can still go unpaid now and then.

## Not done

Two ideas from the review are left for later: removal saved for the best creatures of the other list (+4.2 points for 4c Control on one set of deals, +1.0 on another), and value for cards castable from exile (+1.5 for Azorius Momo, within noise). Tishana's Tidebinder's timing and evoked Deceit, whose discard the engine never allows with dual lands, are open too.

## Reproduce

"Before" is main at `fb350826`. Development runs have 100 seed pairs for each of the 30 pairings.

```
hillsim run A.txt B.txt --unit game1 --pairs 100 --seed 1001 --board none --controls 0 --replay-pairs 0 --pilot skilled --out X.json   # each spell deck with each creature deck; again with --seed 7001
python3 analysis/sides.py results/2026-12-22-review-fixes/dev-before-1001.json results/2026-12-22-review-fixes/dev-after-1001.json
python3 analysis/sides.py results/2026-12-22-review-fixes/dev-before-7001.json results/2026-12-22-review-fixes/dev-after-7001.json
hillsim run DECK... --unit game1 --pairs 50 --seed 1001 --board none --pilot skilled --out results/2026-12-22-review-fixes/game1.json   # all 17 decks
python3 analysis/calibrate.py data/mtgdecks-standard-60d-2026-12-14.txt results/2026-12-22-review-fixes/game1.json --set held | head -9
```
