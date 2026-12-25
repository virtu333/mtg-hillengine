# The learned player on all eleven development decks (2026-12-25)

The first learned player (`2026-12-25-selfplay.md`) trained on two decks, beat `skilled` there with its own lookahead, and did not carry over to decks it had not seen. This is the same network, the same size, trained the same night on all eleven development decks. The six held-out decks and `positions/` stayed out of training. Training used the pilot's games and the network's own games only.

**Answer.** One network for eleven decks does not reach `skilled` in one night. On unseen games across the eleven decks it wins 40.2% alone and 44.8% with its own lookahead, where `skilled` is 50% by construction and the rule policy `skilled-fast` is 25.3%. It is a much better general player than the two-deck network: on the eval's four-deck scorecard it rates 679 alone and 724 with lookahead, against 503 and 586 before, with `skilled-fast` at 594 and `skilled` at 740. On the six held-out decks it plays at the rule policy's level (22.1% alone, 27.1% with lookahead, `skilled-fast` 25.8%), so what it learned still belongs to the decks it trained on. And it is 12 points worse on the first two decks than the network that trained on those two alone, so the limit is training per deck or the network's size, not the method.

## Versions

Every number here was played on main at `8ad68de0` plus this branch (no engine or pilot change):

- `skilled` and `skilled-fast` are the pilots **after PR 219** (the veto, mulligan and kill-search changes).
- The engine is **before PR 217** (the payment changes).
- `net-look:` is the lookahead **after the second review's fixes** (below).

The two-deck write-up's 1,000-game table was played against the pilot before PR 219 and with the lookahead before those fixes. Replayed here on new seeds with the current pilot and the fixed lookahead (`--seed 43`, 600 games a cell), the two-deck network gets the same result: 47.5% alone and 52.0% with lookahead, mean of the four cells (48.1% and 52.5% before). The pilot before PR 219 (`skilled-noVMK`) against the current one on these two decks is 50.0%, so PR 219 did not move this comparison.

## The check of the lookahead

A fresh agent read `net-look:` (added after the first review) with one question: can it see hidden cards or the real shuffle? It found no way. `Engine::determinize` deals the opponent's hand and both libraries afresh, the deciding seat's own library included, and replaces the engine's random generator, before any imagined step; the deal's seed comes from the pilot's own seed. One gap is in the engine and is shared with `skilled`: an opponent's face-down permanent on the battlefield is not dealt afresh. No deck here has one (the two cards with face-down text, Outrageous Robbery and Doomsday Excruciator, exile face down, which is dealt afresh).

Fixed from that check, in PR 220: an option that could not be found after a deal was dropped and a lower-ranked one could win by default, so options are now compared only on deals where every one of them can be played; the re-listed decision is checked to be the same decision; options the activation guard refuses are not looked at.

## Results on the eleven development decks

Single games, each seed from both seats, seeds no training game used. Each row is that pilot holding every deck against `skilled` holding every deck, mirrors included: 121 cells of 40 games, 4,840 games, about plus or minus 1.4 points (`train/score.py --pairs 20 --seed 41`).

| Pilot | Win rate against `skilled` |
| --- | --- |
| `skilled-fast` (the rule policy) | 25.3% |
| `skilled` | 50% by construction |
| `net:` the network alone | 40.2% |
| `net-look:` the network with its lookahead | 44.8% |

By the deck the pilot holds, mean over the eleven opposing decks (440 games, about plus or minus 5):

| Deck | `skilled-fast` | `net:` | `net-look:` | `skilled` | `net-look:` minus `skilled` |
| --- | --- | --- | --- | --- | --- |
| Dimir Midrange | 19% | 30% | 35% | 47% | -11 |
| 4c Control | 19% | 31% | 35% | 46% | -11 |
| Selesnya Landfall | 45% | 51% | 52% | 59% | -8 |
| Mono-Green Landfall | 39% | 51% | 53% | 60% | -7 |
| Dimir Reanimator | 15% | 23% | 29% | 34% | -5 |
| Izzet Spellementals | 23% | 45% | 49% | 55% | -5 |
| Lifegain | 22% | 40% | 48% | 53% | -5 |
| Azorius Momo | 20% | 38% | 46% | 51% | -5 |
| Selesnya Aggro | 41% | 51% | 55% | 58% | -3 |
| Izzet Prowess | 24% | 44% | 48% | 48% | 0 |
| Boros Momo | 12% | 38% | 44% | 43% | +2 |

The `skilled` column is that pilot holding the deck against itself holding each deck, on the same seeds, so the last column is what the network gives up with that deck. With its lookahead it is level with `skilled` with Izzet Prowess and Boros Momo, behind with the other nine, and furthest behind with Dimir Midrange and 4c Control.

On the first two decks alone (`--seed 43`, 600 games a cell, mean of four cells):

| Network | Alone | With lookahead |
| --- | --- | --- |
| Trained on these two decks | 47.5% | 52.0% |
| Trained on all eleven | 35.5% | 40.7% |

## The six held-out decks

The same measure on the six decks no training game used, 36 cells of 80 games, 2,880 games a pilot, about plus or minus 1.9 (`--pairs 40 --seed 42`):

| Pilot | Win rate against `skilled` |
| --- | --- |
| `skilled-fast` | 25.8% |
| `net:` | 22.1% |
| `net-look:` | 27.1% |

## The eval's scorecard

`hillsim eval` on its four development decks (all four are now training decks), 320 games against each ladder pilot.

| Player | Graded decisions | vs pilot | vs skilled-fast | vs skilled | Rating |
| --- | --- | --- | --- | --- | --- |
| `skilled-fast` (reference) | 72% | | | | 594 |
| `skilled` (reference) | 85% | | | | 740 |
| two-deck `net:` | 47% | 72.5% | 46.4% | 30.5% | 503 |
| two-deck `net-look:` | not run | 82.9% | 48.7% | 33.8% | 586 |
| eleven-deck `net:` | 53% | 89.4% | 63.8% | 42.8% | 679 |
| eleven-deck `net-look:` | not run | 94.1% | 68.1% | 47.2% | 724 |

It fails every instant-speed position (0 of 4) and most card-selection ones (36%).

## How it was trained

1. 16,000 games of `skilled` against itself over the 121 pairings (45 minutes, 3.0 million decisions), and the network fitted to its choices: the same choice on 90% of held-back decisions.
2. 30 rounds of 2,000 games of self-play with the network's own lookahead as a second teacher (the recipe that worked on two decks). Round 25 on unseen games: 36.6% alone, 43.4% with lookahead.
3. 50 more rounds of the same. In training games against `skilled` it moved from about 36% to about 40% and was still rising slowly when stopped.

160,000 self-play games in all, about two and a half hours on four cores.

One thing tried and dropped: since `skilled` was still the stronger player, it was asked what it would do at every decision of the network's own games and the network was moved towards that. After four rounds the network was worse on the same unseen seeds (33.1% from 36.6%), and worse against its own earlier versions in training games, so those rounds were thrown away. Why is not established; the pilot is built fresh for each such question and so answers without what it keeps through a game.

## Longer, and larger

Two follow-up runs, to see whether training time or the network's size is what holds it under `skilled`. Same recipe, same recorded games for the start, same engine and pilots as above.

- **Longer.** The network above trained on for 30 more rounds, to 110 (220,000 games).
- **Larger.** A network with every layer twice as wide (1.27 million weights against 338,000; `train.py imitate --wide 2`) from the same 16,000 recorded games (the same choice as `skilled` on 90.4% of held-back decisions against 90.0%), then 60 rounds.

Win rate against `skilled` on the same 4,840 unseen games as the table above (`--pairs 20 --seed 41`), about plus or minus 1.4; rows of one seed are paired, so differences between rows are a little tighter than that.

| Network | Rounds | Alone | With lookahead |
| --- | --- | --- | --- |
| 338,000 weights | 30 | 37.3% | 43.2% |
| 338,000 weights | 60 | 40.1% | 43.8% |
| 338,000 weights | 80 | 40.2% | 44.8% |
| 338,000 weights | 110 | 41.2% | 44.7% |
| 1.27 million weights | 30 | 39.1% | 44.2% |
| 1.27 million weights | 60 | 41.1% | 45.0% |

Neither is the limit by itself. The larger network is a point or two ahead of the smaller one at the same number of games, and reaches at 60 rounds what the smaller one reaches at 110. More rounds add about a point alone from 60 to 110. With the lookahead every row from 60 rounds on sits between 43.8 and 45.0%: the policy gets a little better and the lookahead's result does not move, so what caps `net-look:` here is the lookahead itself (three deals, the network's value at the next turn) and not the policy under it.

What these runs cannot tell apart from "the method stops here": the two-deck network had about 69,000 games for each of its four pairings; these have about 1,800 for each of 121. Thirty more rounds is not the forty times more it would take to match that.

The larger network costs about four times as much a game in training (a round of 2,000 games takes about 2.5 minutes on four cores against 80 seconds). Its weights are not in the repository: it is not better than the committed ones by more than noise. They are in the project's shared folder (`selfplay/eleven/wide/`), with the 110-round weights of the smaller one.

## A wider lookahead, with both sides timed

The lookahead's size can be set in the pilot's name (`net-look@options=4,chance=1,sure=100:FILE`), and `timed:PILOT` keeps the time a pilot spends choosing (`train/score.py --timed`). All rows use the larger network at 60 rounds, against `skilled`, on 2,420 of the unseen games above (`--pairs 10 --seed 41`), about plus or minus 2; the rows are paired. Time is per decision that has a choice, on one core of this machine with all four busy; `skilled` took 2.0 to 2.6 ms in these runs.

| Player | Win rate against `skilled` | Time a decision |
| --- | --- | --- |
| `net:` the network alone | 41.8% | 0.05 ms |
| `net-look:` as trained with (3 options the network gives 8% or more, 3 deals, not where it is 92% sure) | 45.7% | 0.8 ms |
| the same with 8 deals | 46.2% | 1.4 ms |
| the same looking two of its turns ahead | 45.7% | 1.4 ms |
| 8 deals and two turns | 46.5% | 3.0 ms |
| 5 options of 3% or more, 6 deals, not where 97% sure | 47.4% | 1.5 ms |
| 4 options of 1% or more, 3 deals, at every decision | 48.8% | 1.1 ms |
| 6 options whatever their chance, 1 deal, at every decision | 46.8% | 1.5 ms |
| 6 options whatever their chance, 2 deals, at every decision | 49.6% | 3.0 ms |
| 6 options whatever their chance, 3 deals, at every decision | 52.3% | 5.7 ms |
| 4 options whatever their chance, 6 deals, at every decision | 52.8% | 7.8 ms |
| `skilled` | 50% | 2.2 ms |
| `skilled:12` (three times the deals) | 51.1% | 4.5 ms |
| `skilled-deep` (a turn further) | 44.3% | 3.5 ms |

More deals and a longer horizon do nothing. What moves it is where it looks: at every decision, and at options the network itself gives almost no chance. The lookahead used so far skipped any decision the network was 92% sure of and any option under 8%, and the network is sure of itself nearly everywhere (its entropy in training is 0.07), so that lookahead could only choose among plays the network already liked. That is also the teacher the networks above were trained towards, which is a likely reason training levelled off; it was not tested.

Read with time: at about half of `skilled`'s time the learned player is a point under it; at about the same time it is level; with two to three times the time it is two to three points over, and `skilled` given twice the time gains one point. So this is a player about as good as `skilled` for the same thinking, not one that beats it.

Two of these again on other seeds (`--seed 44`, 2,420 games each):

- The 6-option, 3-deal setting played directly against `skilled:12`, the nearest in thinking time (`--reference skilled:12`): 51.6%, at 5.1 ms a decision against 4.5 ms.
- The 4-option setting against `skilled`: 48.1%, at 1.2 ms against 2.6 ms.

Score files and times are in `2026-12-25-selfplay-eleven/lookahead/`. The weights used are the larger network's 60-round ones, kept in the project's shared folder (`selfplay/eleven/wide/net-0060.bin`), not in the repository.

## Training towards the wider lookahead

The larger network was trained on from its round 60 with the 4-option lookahead at every decision as the label (`--label net-look@options=4,chance=1,sure=100,budget=1000:CURRENT`), 20 rounds of 2,000 games. A round took 4 to 9 minutes instead of 2.5, since the label looks at every decision.

Same 2,420 games as the sweep (`--seed 41`), against `skilled` at about 2.1 ms a decision:

| Rounds | Alone | Lookahead, 4 options of 1% | its time | Lookahead held near `skilled`'s time | its time |
| --- | --- | --- | --- | --- | --- |
| 0 | 41.8% | 48.8% | 1.1 ms | | |
| 5 | 43.5% | 50.0% | 1.8 ms | | |
| 10 | 42.1% | 51.7% | 2.6 ms | 51.1% (3 options of 3%) | 2.1 ms |
| 20 | 41.4% | | | 49.2% (3 options of 3%) | 2.3 ms |

The network alone did not move. With the same lookahead setting the win rate rose, and so did the time: the training made the network less sure of its choice (the log's entropy went from 0.07 to 0.21), so more options pass the 1% bar and the lookahead weighs more of them. With the time held near the pilot's, 10 rounds gave 51.1% and 20 rounds 49.2%, which is level with the pilot and not rising. Training was stopped there.

Fresh games for the comparison at equal thinking time (`--seed 47`, 4,840 games each, give or take 1.4), since the settings above were picked on the seed-41 games:

| Player | Win rate against `skilled` | Time a decision | `skilled`'s time |
| --- | --- | --- | --- |
| 10 rounds of this training, lookahead of 3 options of 3% | 50.8% | 1.75 ms | 2.0 ms |
| before this training, lookahead of 6 options, 2 deals | 50.0% | 3.0 ms | 2.0 ms |

Both are level with the pilot. The trained network gets there on a little less time than the pilot and about 60% of the time the untrained one needs, which is the whole gain. Neither beats the pilot.

So the answer to the guess in the section above is no: the label that could not show the network a new play was not what held it. Twenty rounds (40,000 games) is a short run, so a slow gain is not ruled out.

## What this does not show

- That much more of the same gets there. Thirty more rounds and a network four times the size each added a point or two (above); a run forty times longer was not tried.
- Anything about best-of-three or sideboarding: game 1 only.
- Play against people. `skilled` is the yardstick here and it does not pass calibration against public results.

## What would be next

- Fewer pairings per network (one network per deck, or per archetype), since the two-deck one reached `skilled`.
- Positions for what it fails: instant-speed play and card selection.

## Files

Weights `data/net-eleven-2026-12-25.bin`. Reports and training logs in `2026-12-25-selfplay-eleven/` (`longer-larger.json` holds the rows of the last table). Checkpoints of every fifth round are in the project's shared folder under `selfplay/eleven/` (the wider-lookahead rounds 65 to 80 in `wide-look/`; their score files are in `2026-12-25-selfplay-eleven/wide-look/`).

```
hillsim run A.txt B.txt --unit game1 --pilot-for A=net-look:data/net-eleven-2026-12-25.bin
```
