# A fitted evaluation for the pilot (2026-12-15)

> **Correction, 2026-12-22.** Where this page sets the spell decks' share of games (about 37% to 38%) beside the public 48% and 54%, it compares games, every pairing alike, with matches weighted by how often a pairing is played. Like for like the simulator stood at about 24% (60 days) and 27% (30 days). Changes from one pilot to another are not affected. See `2026-12-22-review-fixes.md`.

Exploratory. Step two of "tests, then a learned evaluation": fit the pilot's evaluation on its own games, with tempo, the race, answers against threats and exposure to sweepers as inputs, and measure what it changes.

## Summary

- A model with 55 strategic inputs, fitted to 6,600 of the pilot's own games, predicts who wins a held-back position a little better than the hand-set evaluation (log loss 0.535 against 0.556).
- As the lookahead's evaluation it does not make the pilot stronger: 48.9% head to head (between 47.4 and 50.4), the spell decks' share against the creature decks unchanged (+0.0 points, between −2.2 and +2.3), and 11% more run time. It is left off.
- For choosing cards it fixes what the test positions found: Stock Up and Duress now take the card the board asks for, and scry sends away a removal spell that kills nothing. In games it is level within what these runs can see (50.6% head to head, between 49.2 and 52.1; spell decks +1.2 points, between −0.1 and +2.6), and it costs 20% more run time (17% and 11% in later timings, see After the merge). It is on by default, with "a play, then keep the rest of the mana open" from the same work.
- The default pilot passes 89% of the test-position seeds (82% before), 53 of 63 positions on every seed (49 before) and 6 on none (9 before).
- The gap to public data is where it was: the spell decks win 38.4% of their games against the creature decks on the development decks (37.7% before; public data says 48% to 54%), and the held-out decks score as they did (gap 22.6 points on the 30-day cells, as in the third round, and 24.9 on the 60-day cells against 25.4). No set of cells passes.

## What was built

**A play, then hold.** At a main-phase decision the lookahead compared "cast this" (and then whatever the rules cast next) with "keep all the mana open". It now also tries each play followed by nothing more at sorcery speed for the rest of the turn (`search.rs`, `Cand::Then`), so a two-drop with the counterspell still up is one plan. `skilled-noT` takes it away.

**The strategic model** (`strat.rs`). Who wins from a position, as a logistic function of 55 inputs for the player whose turn is starting and for the other player, each on its own so that a weight can differ by side. No input names a card or a deck.

| Group | Inputs |
| --- | --- |
| Material | life, creatures (count and worth), other permanents, mana, planeswalker loyalty, engines (permanents that pay again and again), what the graveyard still offers |
| Hand | spells, lands, card draw |
| Tempo | share of next turn's mana the hand can use, lands short of the hand's costliest spell, spare lands |
| The race | share of the other side's life an attack takes, lethal on board, turns ahead in the race, evasive power |
| Answers against threats | removal in hand that kills a creature now on the other side and removal that does not (burn is checked against toughness), the worth of the best creature it kills, a sweeper in hand against the other side's extra creatures, counterspells, the other side's counterspell with mana open and its open mana |
| Exposure | creatures beyond two that a sweeper in the other deck would take (by how many sweepers that deck still has unseen), threats kept in hand against them |
| Long game | the difference in card draw and expensive cards left in the two decks, growing with the turn |
| Other | the hand-set evaluation, the turn, who played first |

**The fit.** `hillsim strat-dump` plays the 11 development decks against each other (every pairing and the mirrors, 100 games each, seats swapped) with the skilled pilot, 8% of a player's own main-phase decisions taken at random so that the games pass through positions the pilot would not choose, and writes the inputs at the start of every turn with whether the player on turn went on to win: 94,222 positions of 6,600 games. `analysis/fit_strat.py` fits a logistic regression with a small pull to zero and scores it on the 658 games it held back.

| Held-back positions (9,459) | Log loss | Favoured side won |
| --- | ---: | ---: |
| always the average | 0.693 | 51.8% |
| hand-set evaluation alone | 0.556 | 69.4% |
| the strategic model | 0.535 | 71.0% |

The gain is in every part of the game (turns 1 to 4: 0.660 against 0.666; turns 9 to 14: 0.432 against 0.460). An earlier fit to 3,960 games with 53 inputs gave 0.556 against 0.567 on its own held-back games.

What the weights say, as a typical difference in log-odds: the hand-set evaluation carries most (1.6), then each side's mana (0.9, 0.7), spells and lands in hand (0.3 each), creature counts and life (0.2 each). Of the new inputs the largest are the creatures a sweeper would take (0.18 against the side that has them out, 0.16 for the side with the sweepers), mana the hand can use (0.17), removal with nothing to kill (0.16 against) and spare lands (0.13 against). On top of what the hand-set evaluation gives a card for its cost, a removal spell in hand counts like any other spell when it kills something worth six, and for nothing when it kills nothing. Counterspells in hand, the race clock beyond what the hand-set evaluation already has, and card draw in hand carry almost no weight. Some weights only correct the hand-set evaluation, which is one of the inputs: "they have lethal next turn" comes out positive, which takes back most of what the hand-set evaluation subtracts for it.

The model knows no deck, so its error deck by deck says what the inputs miss: on held-back games Selesnya Aggro wins 9 points more than its positions look and Izzet Prowess 7 less.

**Two uses.** `skilled@FILE` scores the lookahead with the model in place of the hand-set evaluation. `skilled+FILE` chooses cards with it (`cards.rs`): where an effect offers cards, a card is worth what it does to the model's chance of winning in the hand it would join or leave. That covers Stock Up and other looks at the top cards that go to the hand, a hand the pilot is shown (Duress), scry and surveil (a card stays if the chance with it drawn is at least the average over the rest of the library; for surveil the average counts the card in the graveyard), and discards. An offer is read only when the effect's text says where the card goes; a card to exile from a graveyard or to cast from the hand stays with the rules, and so does which land to take, because the rules know the colours. Cards of the other player's hand that no effect shows are not read: in the copy of the position the model looks at they are dealt afresh from their hand and library together, as many as they hold. Both players inside a lookahead choose cards the same way.

## Test positions

100 seeds each (`results/2026-12-15-fitted-evaluation/positions-*.json`).

| | Third-round pilot (`skilled-noCT`) | + a play, then hold (`skilled-noC`) | + cards by the model (`skilled`, the default) | + lookahead scored by the model (`skilled@src/strat_weights.tsv`) |
| --- | ---: | ---: | ---: | ---: |
| share of seeds passed | 82% | 84% | 89% | 90% |
| passed on every seed | 49 | 50 | 53 | 56 |
| passed on no seed | 9 | 9 | 6 | 6 |
| card selection (8 positions) | 62% | 62% | 99% | 100% |
| mana and tempo (8) | 82% | 96% | 98% | 100% |
| card advantage (6) | 72% | 72% | 72% | 83% |

What changed for the default pilot:

| Position | Before | Now |
| --- | ---: | ---: |
| a two-drop now and the counterspell still up | 3 | 100 |
| Stock Up now, No More Lies still up | 69 | 100 |
| Stock Up takes the sweeper when the board is lost without it | 0 | 100 |
| Duress takes the sweeper when the board is winning | 0 | 100 |
| scry away the card that does nothing on this board | 0 | 95 |

The scry position is at the model's line: it rates a Shock that kills nothing a little above a spare land, so Shock goes away only because the pilot is far behind and the average is taken over chances, which favours the few cards that would change the game.

One position was changed. "Stock Up takes the sweeper" had a Great Hall of the Biblioplex among the lands, and on most seeds the pilot made it a creature to block and never cast Stock Up, a fair play when it can't know the top five cards. The land is now a second Hallowed Fountain, so the position asks only which cards Stock Up takes. The pilots without the model still fail it on every seed.

Six positions are passed on no seed, the same six with any of the four pilots: more creatures into a sweeper when three already win, the two attacks at a planeswalker, the flash blocker cast a step early, the slow two-land keep, and the creature cast before combat. None is about what a position is worth at the end of a lookahead; each is about which options the pilot tries or which rule answers. The sweeper position shows it: with the model as the evaluation, "pass" and "cast Grizzly Bears" score the same to the last digit, because a pass in the lookahead is followed by the rules casting the Bears after combat. There is no option that keeps a card back.

## Games

Development decks, game 1, no sideboards, 50 seed pairs a pairing on the same seeds as the earlier rounds (`--seed 1001`), so reports are compared deal by deal. "Spell side" is the share of the 3,000 games between a spell deck and a creature deck that the spell deck wins (`analysis/sides.py`); the change is against the row named, with a 95% range from the spread over the 30 pairings. Head to head is `analysis/versus.py` on a ring of 11 pairings, 200 games each way (4,400 games), seed 31.

| Pilot | Spell side | Change | Head to head | Gap to public, 30 and 60 days | Core-seconds |
| --- | ---: | --- | --- | ---: | ---: |
| third round (`skilled-noCT`) | 37.7% | | | 17.4, 15.6 | 1,232 |
| + a play, then hold (`skilled-noC`) | 37.1% | −0.6 (−1.3 to +0.2) against the third round | 50.5% (49.0 to 51.9) against the third round | 18.3, 17.4 | 1,266 |
| + cards by the model (`skilled`) | 38.4% | +1.2 (−0.1 to +2.6) against the row above | 50.6% (49.2 to 52.1) against the row above | 16.8, 16.9 | 1,518 |
| + lookahead scored by the model | 38.4% | +0.0 (−2.2 to +2.3) against `skilled` | 48.9% (47.4 to 50.4) against `skilled` | 19.1, 14.9 | 1,691 |
| the same, spell decks only | 38.7% | +0.4 (−1.4 to +2.1) against `skilled` | | | 1,578 |

Public data has the spell side at 48% (60 days) and 54% (30 days). Against the third round the default pilot is +0.7 points (−0.7 to +2.0). Core-seconds are the development run's games added up over the four cores, on the build after the speed-up work. `skilled-noCT` on this build plays the third round's 5,500 games again, pairing for pairing (all 55 digests of `results/2026-12-14-skilled-pilot/round3-dev-game1.json`).

**A play, then hold** is level in games. It is kept because it is the right play in both positions that test it, at 3% more run time. Its head-to-head figure is from the first build of this work; the review's fixes change no game of this pilot (all 55 pairings of the development run play out the same before and after).

**Cards by the model** is level within what these runs can see, and what they see leans its way: 50.6% head to head, the spell side up 1.2 points, 4c Control up 3.2 and Izzet Spellementals up 2.8 against the five creature decks, the other four spell decks within about a point. It is kept because it makes the plays the positions ask for. It costs 20% more run time: 49% more in Dimir Midrange's pairings and 9% to 27% in the other decks'. Each choice takes a copy of the position and several readings of the model (a scry or surveil choice one for every different card left in the library, twice for surveil), and the players inside a lookahead choose the same way. A profile of two games of 4c Control against Dimir Midrange has 22% of the instructions in the model's inputs: 104,000 readings, 88,000 of them for scry, surveil and cards for the hand and 16,000 for discards, far more than two games have such choices, so nearly all of them are inside lookaheads. Leaving those to the rules would take most of the cost back, but it changes games and needs its own measurement; it was not done here.

**The model as the lookahead's evaluation** is left off. It reads positions better on paper (the fit, and three more test positions passed on every seed), but in games the spell side does not move (+0.0 points with every deck on it, +0.4 with only the spell decks on it), head to head it wins 48.9% (47.4 to 50.4) against the default pilot, and it costs 11% more run time. `skilled@src/strat_weights.tsv` runs it.

On the first build of this work it had looked like a gain for the spell decks: +2.0 to +2.2 points in three runs with every deck on it. Head to head it was level or behind (49.2% and 49.6%), and a run with the model on the spell decks only gave +0.2, so those points came from the creature decks playing worse with it, not from the spell decks playing better. On the final code, after the review's fixes to the card choices that every pilot in the comparison uses, the same run gives +0.0. Each range is about two points either way, so the two results don't contradict each other, and neither is a reason to turn it on.

The lesson for later rounds: when both decks of a pairing change pilot, a gain for one group has to be split by who changed before it is believed. `--pilot-for` does that in one run.

## Held-out decks

All 17 decks were played once on the final code, with the earlier rounds' command and seeds (`2026-12-15-fitted-evaluation/game1.json`: 13,600 games, none unresolved, every replay check repeated, all 17 identical-list controls pass, 38 minutes). The default pilot was chosen on the development runs above before this run was read, and the held-out cells were scored once, as summary lines:

| Cells: gap, error beyond noise, r, slope | Third round (`round3-game1.json`) | This round (`game1.json`) |
|---|---|---|
| All, 30 days (34 cells), and favourite right | 19.9, 21.9, 0.37, 0.15, 4 of 6 | 19.6, 21.3, 0.43, 0.18, 5 of 6 |
| All, 60 days (82 cells), and favourite right | 20.0, 22.4, 0.13, 0.06, 14 of 19 | 20.5, 22.3, 0.16, 0.07, 15 of 19 |
| Development, 30 days (18 cells) | 17.4, 19.9, 0.09, 0.07 | 16.8, 18.6, 0.19, 0.12 |
| Development, 60 days (41 cells) | 15.6, 17.2, 0.28, 0.18 | 16.9, 17.8, 0.29, 0.18 |
| Held out, 30 days (16 cells) | 22.6, 23.9, 0.57, 0.18 | 22.6, 23.9, 0.59, 0.19 |
| Held out, 60 days (41 cells) | 25.4, 27.4, 0.04, −0.03 | 24.9, 26.9, 0.08, −0.02 |

Nothing passes (a pass needs an error beyond noise of 7 points or less, a slope of 0.5 or more, and the favourite right in 70% of the clear cells). No set of cells moved by more than a point and a half, some up and some down. Calling every cell even still has a smaller gap than the simulator (10.4 points on the 30-day cells, 7.7 on the 60-day cells), so simulated matchup rates stay out of deck choice.

## What this says about the next step

Since the first skilled pilot, nothing has moved the spell side by more than a point or two against a gap of 10 to 16: five more rules, three kinds of lookahead (longer, wider, nested), two fitted evaluations. This round adds a reason: a better reading of where a lookahead ends does not help when the options it compares are the same ones, played out by the same rules. The test positions point the same way. What is left of them is about which plays get tried (attacks split between a player and a planeswalker, a blocker held until blocks, a threat held back from a sweeper) and about plans longer than a turn.

Two things would be new, and both are larger than this round:

- **A search that plans over several turns with the other player's hand as a belief** (information-set search), with this model or the hand-set evaluation at the end. The engine's cost a move limits it today: the speed-up work's profile has about 40% of game time in listing legal moves.
- **Learning the choice itself from games** (a policy fitted to the outcomes of the pilot's own alternatives, round after round). A million games is 16 to 19 hours on this 4-core machine after the speed-up.

Neither is approved, and each is a bet. Two smaller steps would say whether the bet is worth making:

- **The pilot against the team's recorded games.** At each recorded decision, does the pilot choose what the player chose, and where it does not, which kinds of decision. It needs enough recorded games, and positions carried across from the other engine (Phase), which is its own piece of work.
- **Learning the choice for one deck in one bad pairing.** If a choice learned for 4c Control against Mono-Green alone can't lift it, the wider version won't either, and the gap is somewhere other than the pilot. If it can, it may be by exploiting this creature pilot and not by playing well, so a gain there would be a reason to go on, not a result.

## After the merge

**Run time.** Two changes that alter no game took back about half of what card choices by the model cost. The model's inputs read the two sides of the board once where they read them twice (the hand-set evaluation and the attack each side threatens come from the same reading), and a surveil no longer works out an average it does not use. Every game of the development run plays out as before (all 55 digests of `dev-game1.json`, and the six pairings checked of `dev-scored-game1.json`). Timed in turn on the development decks at 16 seed pairs a pairing, twice: the default pilot took 29% and 23% more core-seconds than `skilled-noC` before, 17% and 11% after, and the new build is 9% faster than the old both times. The rest of the cost is the playouts choosing cards by the model; leaving those to the rules would change games, so it waits with the rest of the pilot work.

Those timings also say how far to trust the run-time figures above. Two runs of one build a few minutes apart differ by about 5% on this machine, and the 20% in the table (one pair of runs) sits beside 29% and 23% here. The 3% for a play, then hold is from runs an hour apart and is inside that noise.

**Study ids.** An outside review found that a pilot with weights from a file (`skilled+FILE`, `skilled@FILE`) counted in a study's id by the file's name alone, so weights fitted again under the same name gave new results the id of the old study. The id now reads what the file held, and so does the pilot a report names (`skilled@w.tsv weights 1a2b3c4d5e6f`), which is what the workspace groups studies by. A weights file is read once a run, for the check before the first game, the games and the hash alike. The reports beside this file that use `skilled@src/strat_weights.tsv` were never exposed: that file is among the sources every id already hashes, and it has had one fit.

## Reproduce

```
cd sim && cargo build --release
D=../harness/decks/meta-2026-12-14
DEV="$D/4c-control.txt $D/azorius-momo.txt $D/boros-momo.txt $D/dimir-midrange.txt $D/dimir-reanimator.txt $D/izzet-prowess.txt $D/izzet-spellementals.txt $D/lifegain.txt $D/mono-green-landfall.txt $D/selesnya-aggro.txt $D/selesnya-landfall.txt"
R=results/2026-12-15-fitted-evaluation

# the fit
./target/release/hillsim strat-dump $DEV --pilot skilled-noC --games 100 --seed 2 --out d2.f32
python3 analysis/fit_strat.py d2.f32 --out weights.tsv

# test positions
./target/release/hillsim positions positions --seeds 100 --pilot skilled --out $R/positions-skilled.json

# development decks
run() { ./target/release/hillsim run $DEV --unit game1 --pairs 50 --seed 1001 --board none --controls 0 --trust ../harness/card-trust/standard.tsv "$@"; }
run --pilot skilled --out $R/dev-game1.json
run --pilot skilled-noC --out $R/dev-rules-game1.json
X=skilled@src/strat_weights.tsv
run --pilot $X --out $R/dev-scored-game1.json
run --pilot skilled --pilot-for 4c-control=$X --pilot-for azorius-momo=$X --pilot-for dimir-midrange=$X --pilot-for dimir-reanimator=$X --pilot-for izzet-prowess=$X --pilot-for izzet-spellementals=$X --out $R/dev-scored-spell-side-game1.json
python3 analysis/sides.py results/2026-12-14-skilled-pilot/round3-dev-game1.json $R/dev-rules-game1.json
python3 analysis/sides.py $R/dev-rules-game1.json $R/dev-game1.json
python3 analysis/sides.py $R/dev-game1.json $R/dev-scored-game1.json $R/dev-scored-spell-side-game1.json

# head to head (deck order as in the ring)
RING="$D/4c-control.txt $D/mono-green-landfall.txt $D/dimir-midrange.txt $D/selesnya-aggro.txt $D/azorius-momo.txt $D/lifegain.txt $D/dimir-reanimator.txt $D/boros-momo.txt $D/izzet-spellementals.txt $D/selesnya-landfall.txt $D/izzet-prowess.txt"
python3 analysis/versus.py skilled skilled-noC $RING --pairs 100 --seed 31
python3 analysis/versus.py $X skilled $RING --pairs 100 --seed 31

# all 17 decks, and the summary lines only
./target/release/hillsim run $D/*.txt --unit game1 --pairs 50 --seed 1001 --board none --controls 400 --trust ../harness/card-trust/standard.tsv --out $R/game1.json
for w in 30 60; do for s in all dev held; do python3 analysis/calibrate.py data/mtgdecks-standard-${w}d-2026-12-14.txt $R/game1.json --set $s | head -9; done; done
```

The reports beside this file were made by the build of the sources this pull request ends on. The data of the fit (`d2.f32`, 22 MB) and the head-to-head output are not kept. Figures said to be from the first build are from before the review's fixes and have no report here. `--set held` without `head -9` prints rows for the held-out decks; anyone who tunes a pilot after reading them has to say so.
