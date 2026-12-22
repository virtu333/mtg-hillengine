# Skilled pilot: calibration against public matchup results, 2026-12-14

> **Correction, 2026-12-22.** Where this page sets the spell decks' share of games (about 37% to 38%) beside the public 48% and 54%, it compares games, every pairing alike, with matches weighted by how often a pairing is played. Like for like the simulator stood at about 24% (60 days) and 27% (30 days). Changes from one pilot to another are not affected. See `2026-12-22-review-fixes.md`.

Exploratory. The question: with a pilot that mulligans, holds up interaction, blocks and sequences by rule and looks one turn ahead, do simulated matchup rates track MTGDecks' public matrix for the 17 Standard meta decks?

## Verdict

No. The skilled pilot does not pass, on the development decks or on the held-out decks. It is much closer than the first pilot, and what is left is mostly one kind of error.

All cells with at least 20 public matches, final code, game 1 turned into match rates (`2026-12-14-skilled-pilot/final-game1.json`), beside the first pilot on the same decks (`pilot`, best of three, no sideboarding):

| Public data | Pilot | Gap (points) | Error beyond noise | r | Slope | Favourite right |
|---|---|---|---|---|---|---|
| 30 days, 34 cells, 1,122 matches | `pilot` | 36.2 | 40.3 | −0.04 | −0.02 | 4 of 6 |
| | `skilled` | 20.0 | 21.0 | 0.40 | 0.18 | 5 of 6 |
| 60 days, 82 cells, 7,175 matches | `pilot` | 30.3 | 34.6 | −0.06 | 0.00 | 10 of 19 |
| | `skilled` | 19.9 | 21.8 | 0.16 | 0.07 | 14 of 19 |

A pass needs error beyond noise of 7 points or less, a slope of at least 0.5 and the favourite right in 70% of the clear cells. Calling every cell even has a gap of 10.4 points on the 30-day cells and 7.7 on the 60-day cells, so the simulator is still worse than saying nothing.

Split by whether the pilot was tuned on the decks:

| Cells | 30 days: gap, error beyond noise, r, slope | 60 days: gap, error beyond noise, r, slope |
|---|---|---|
| Development (11 decks) | 19.3, 20.7, 0.08, 0.07 (18 cells) | 17.0, 18.3, 0.26, 0.17 (41 cells) |
| Held out (either deck among the 6) | 20.7, 21.3, 0.64, 0.22 (16 cells) | 23.3, 25.5, 0.09, −0.01 (41 cells) |

The held-out cells are worse on the larger sample, as expected of decks nobody looked at. Best of three with sideboarding scores the same (gap 20.5 and 20.1 points over all cells; see The final runs). Simulated matchup rates stay out of deck choice.

A second round after the first pull request (Second round, below) tested the explanation this write-up first gave for what is left, found it wrong, and narrowed the error to one thing: creature decks beat spell decks too often. "What to do next" is rewritten from that round. A third round tried five single rules that outside reviews had named. Four are fixed and move nothing that can be measured; the fifth made the result worse and is left out (Third round, below). All 17 decks played again on that round's code score the same over all cells as the table above (gap 19.9 points on the 30-day cells and 20.0 on the 60-day cells), with the development cells 1.4 to 1.9 points better and the held-out cells 1.9 to 2.1 points worse.

## Where the error is

**Mostly in how strong each deck is against everyone.** The second block of `calibrate.py` takes each deck's overall strength in the simulator out of every cell (the pairing's log-odds minus the difference of the two decks' average log-odds against the other 16), and scores what is left:

| Cells | Error beyond noise, as simulated | With deck strengths taken out | r | Slope | Favourite right |
|---|---|---|---|---|---|
| 30 days, all | 21.0 | 8.6 | 0.52 | 0.46 | 4 of 6 |
| 30 days, development | 20.7 | 9.2 | 0.23 | 0.44 | 2 of 3 |
| 30 days, held out | 21.3 | 7.9 | 0.71 | 0.46 | 2 of 3 |
| 60 days, all | 21.8 | 8.9 | 0.40 | 0.34 | 18 of 19 |
| 60 days, development | 18.3 | 6.4 | 0.44 | 0.56 | 11 of 11 |
| 60 days, held out | 25.5 | 11.3 | 0.37 | 0.23 | 7 of 8 |

So the simulator now knows something about which pairings go better or worse than the two decks' averages say: with deck strengths out it names the public favourite in 18 of the 19 clear 60-day cells (the first pilot: 11 of 19, a coin flip). But its edges are two to three times too large, and it is still short of the 7-point bar. Scaled down by one factor fitted on the other cells and tested on the cell left out, the pairing signal beats "every cell even" by half a point to a point (7.2 against 7.7 on the 60-day cells, 9.3 against 10.4 on the 30-day cells), which is not worth using yet.

**The decks the pilot plays too well are the ones that play creatures and attack.** Development decks against their development opponents, 60-day cells, simulated minus public match rate, and the deck's strength in the simulator against all 16 opponents (log-odds; 0 is average):

| Deck | Public | Simulated | Difference | Sim strength |
|---|---|---|---|---|
| Dimir Reanimator | 48.7 | 35.3 | −13.4 | −0.23 |
| Izzet Prowess | 47.3 | 35.4 | −11.9 | −0.60 |
| Dimir Midrange | 50.0 | 38.9 | −11.1 | −0.03 |
| Azorius Momo | 48.5 | 39.1 | −9.3 | −0.32 |
| Izzet Spellementals | 45.4 | 37.1 | −8.3 | −0.04 |
| 4c Control | 52.3 | 47.3 | −5.0 | +0.21 |
| Lifegain | 52.1 | 61.2 | +9.0 | +0.51 |
| Boros Momo | 47.8 | 60.3 | +12.5 | −0.04 |
| Mono-Green Landfall | 53.2 | 74.4 | +21.2 | +0.93 |
| Selesnya Landfall | 44.3 | 68.3 | +24.0 | +1.05 |
| Selesnya Michelangelo | 46.2 | 70.4 | +24.3 | +1.01 |

In public data these decks are within a few points of each other. In the simulator the three green creature decks win about 70% of their matches and the decks built on instants, counterspells, flicker tricks and the graveyard lose to them far too often. The worst development cells of the final run: Dimir Reanimator against Mono-Green Landfall 10% simulated against 39% public (272 matches), Izzet Spellementals against Mono-Green 16% against 51% (218), Izzet Prowess against Lifegain 13% against 50% (58), Dimir Midrange against Mono-Green 23% against 48% (304), 4c Control against Mono-Green 22% against 42% (164).

**It is the rule policy, not the lookahead's depth, width or evaluation.** Checks on 4c Control against Mono-Green Landfall, 100 games on the same seeds, share won by 4c Control (public: 42% of matches over 60 days, about 45% of games if every game were alike):

| 4c Control's pilot | Mono-Green's pilot | 4c Control wins |
|---|---|---|
| `skilled` | `skilled` | 23% |
| `skilled-fast` (policy alone) | `skilled-fast` | 16% |
| `skilled` | `skilled-fast` | 40% |
| `skilled-fast` | `skilled` | 5% |
| `skilled-deep` (two turns ahead) | `skilled` | 22% |
| `skilled:16` (16 deals, not 4) | `skilled` | 24% |
| `skilled` with its own life, hand or the opposing board weighted 1.5 to 2 times | `skilled` | 19% to 23% |
| `skilled` that overrules the policy only on a clear margin over the same deals | `skilled` | 21% and 24% |
| `skilled` | `pilot` (the first pilot) | 85% |

The lookahead is worth about as much to each side, and more of it, a longer one, a differently weighted one or a more cautious one does nothing for the control deck. (The last two were tried on a scratch build and are not in the code.) What the lookahead can't repair is the rule policy underneath: it proposes the options, and it plays both seats in every imagined future. (The second round tested the second half of that sentence and it does not hold: giving the imagined players a lookahead of their own changes nothing.) A deck whose turns are "play a land, cast the biggest creature, attack if it is safe" is played close to its potential. A deck that has to choose which threat to answer, when to sweep, when to ramp and when to hold mana is not.

Seen in traces of lost games (development decks only), things a good player would do differently:

- The opponent's imagined turn is played by the policy alone, which sequences worse than the opponent really does (Icetill Explorer before the fetch land, which loses a landfall). The same deal plays out differently after different options, and that moves a comparison by more than the options differ. (It happens, but it is not what costs the spell decks their games: see the second round.) One example: Jeskai Revelation returned a Forest to its owner's hand against two Sapling Nurseries, because the line that returned a Nursery happened to meet a better-sequenced opponent in two of three deals.
- Creatures with flash that tap attackers are cast on the pilot's own turn: Eddymurk Crab on the opponent's turn in 4 of 39 casts, Floodpits Drowner in 7 of 35. The policy never acts at the opponent's beginning of combat, the last moment to tap a creature before it attacks. (Fixed in the second round.)
- A repeating enchantment (Sapling Nursery) is worth its mana cost to the evaluation; only creatures get the bonus for being an engine. Removal went to the vehicle beside it. (Fixed in the second round.)
- Together as One was cast for three colours when Great Hall of the Biblioplex could have paid a fourth: converge payment doesn't seem to reach for restricted mana.

Other measurements from the final run: the player who starts wins 54.9% of 13,595 decided games; a game lasts 15.5 turns counting both players' turns, so games are short; the three green creature decks won about 70% of their games on the play and about 55% on the draw in a development run.

## Second round: why the spell decks lose to the creature decks

After the first pull request, one more round looked only at the largest error. Among the development decks, call the six built on instants, counterspells, tricks and the graveyard the spell decks (Dimir Reanimator, Izzet Prowess, Dimir Midrange, Azorius Momo, Izzet Spellementals, 4c Control) and the five that win with creatures on the table the creature decks (Mono-Green Landfall, Selesnya Landfall, Selesnya Michelangelo, Lifegain, Boros Momo). Over the 30 pairings between the two groups:

| Source | Spell side wins |
|---|---|
| Public, 60 days | 48.1% of 2,247 matches |
| Public, 30 days | 53.9% of 421 matches |
| Simulated game 1, final run | 36.2% of 3,000 games |
| Simulated game 1 with this round's rule fixes, same seeds | 37.5% of 3,000 games |
| Simulated best of three, final run: game 1 | 36.6% of 1,800 games |
| Simulated best of three: games 2 and 3, default sideboard plans | 41.0% of 2,708 games |
| Simulated best of three: matches | 33.3% of 1,800 matches |

Cell by cell on the 60-day data (cells with 20 or more public matches, game 1 turned into a match rate), the spell deck's simulated match rate is 23 points under its public one over these pairings (21 cells, 2,139 matches). Inside either group there is no such lean: the mean absolute difference is 7 to 9 points spell deck against spell deck (15 cells) and 6 to 11 creature deck against creature deck (5 cells), which is about what sampling noise gives. So the error in "Where the error is" is one thing: creature decks beat spell decks too often.

### What it is not

Unless another pairing is named, each check is 4c Control against Mono-Green Landfall, 100 games on the same seeds (`--seed 1`), and the number is the share of games 4c Control won (public: 42% of 164 matches over 60 days). The two tables are on the final code, where it wins 25%. The hidden-information and weight checks were scratch builds on the merged pilot, where it won 23%. With 100 games the range is about ±8 points, so only large differences mean anything.

**Not the imagined turns.** The first write-up's leading suspicion was that options are compared through futures that the bare policy plays out for both seats. New pilot variants put a lookahead inside the lookahead:

| 4c Control's pilot | Mono-Green's pilot | 4c Control wins |
|---|---|---|
| `skilled` | `skilled` | 25% |
| `skilled-nest` (the imagined opponent looks ahead on its own turn) | `skilled` | 20% |
| `skilled-nestall` (and at its responses on the pilot's turn) | `skilled` | 23% |
| `skilled-nestboth` (and the pilot's own later decisions look ahead) | `skilled` | 28% |
| `skilled-deep-nestboth` (the same, two turns ahead) | `skilled` | 21% |
| `skilled` | `skilled-nest` | 28% |
| `skilled-nest` | `skilled-nest` | 25% |
| `skilled-nestboth` | `skilled-nestboth` | 26% |

No difference for either side or for both, at 10 to 45 times the cost a game in these runs (two turns ahead, 92 times).

**Not hidden information.** A scratch pilot that deals nothing afresh, and so sees the opponent's hand and both libraries (not in the code): 4c Control 26% (23% without), Dimir Midrange against Mono-Green 41% (39% without), Izzet Spellementals against Mono-Green 40% (34% without). The other way round, with Mono-Green seeing 4c Control's cards, 4c Control drops to 15%. Information is worth a few points to whoever has it and does not favour the spell decks.

**Not the weights of the evaluation.** Scratch pilots with the six terms (own life, board and hand, and the opponent's three) weighted by deck, against Mono-Green: for Dimir Midrange (39% unweighted) eight settings gave 26% to 43%, for Izzet Spellementals (34%) eleven gave 24% to 39%. The defensive settings (own life or the opposing board counted 1.5 to 2 times) were the worst, 3 to 13 points down. The best were 4 and 5 points up, inside the noise. Weighting Mono-Green's own evaluation changed nothing.

**Not the creature decks' speed.** Against a deck of 60 Islands, 100 games each, the mean turn of the kill: Izzet Prowess 4.38, Selesnya Michelangelo 4.61, Mono-Green Landfall 4.89 (by turn four in 31% of games, by turn five in 81%), Selesnya Landfall 5.05, Lifegain 5.47, Boros Momo 5.50. Nothing there looks like an engine error that makes a deck faster than its cards allow, and the cards in these lists went through the Standard card check one by one.

**Where the lookahead earns its points.** With the lookahead taken away from one kind of decision at a time (`skilled-no` and a letter):

| Lookahead taken from | From Mono-Green: 4c Control wins | From 4c Control: 4c Control wins |
|---|---|---|
| nothing | 25% | 25% |
| attacks | 23% | 23% |
| blocks | 25% | 23% |
| which land to play | 22% | 19% |
| targets and modes | 25% | 22% |
| what to cast or activate, and when | 32% | 12% |
| everything (`skilled-fast`) | 40% | 5% |

With the lookahead taken from both, 4c Control wins 17%. Both sides get their points from the same place, the choice of what to cast and when. `hillsim usage --overrules` lists what that is (100 games on the final code): 4c Control's lookahead chooses something else than its policy at 375 of 2,285 such decisions, mostly keeping the mana open where the policy would cast Jeskai Revelation, Inevitable Defeat, Stock Up or Consult the Star Charts in its main phase, and then casting them in response. Mono-Green's does at 302 of 1,511: activating Ba Sing Se where the policy passes or cracks a fetch land first, crewing Lumbering Worldwagon and using Sapling Nursery's protection in response to removal, Earthbender Ascension before Mossborn Hydra.

**Sideboarding, in part.** Public results are matches, and the spell decks do better after sideboarding: 36.6% of game 1s and 41.0% of post-board games in the best-of-three run with the default plans. To see what better plans could add, two pairings were played as single games on fixed lists.

*Corrected after the pull request.* These checks were first separate runs of 400 games a list "on the same seeds", and this section said so. That did not pair them: the shuffle goes by position, so a list with other cards draws other hands from the same seed, and each difference between two rows carried about ±6 points. They were played again with `hillsim compare` (see the README), twice: 400 seed pairs on one set of deals (`2026-12-14-skilled-pilot/paired/first-run/`), and after a review of `compare` changed how it picks its seeds, 400 on another (`paired/`). The first row of each table is a win rate over both runs, 1,600 games. Every other row is a difference from it in points: the mean of the two runs with its 95% range, then each run's own figure in brackets. A difference is taken between lists on the same deals. Two columns, and two tables, are on different deals, so a figure in one must not be subtracted from a figure in another: that difference has the ±3 points of an unpaired one.

| Dimir Reanimator's 60 | against Mono-Green's main deck | against Mono-Green's default plan |
|---|---|---|
| main deck | 30.5% [31.5, 29.5] | 32.8% [32.2, 33.4] |
| default plan: +1 Deadly Cover-Up, −1 Duress | +1.6 (+0.1 to +3.1) [+1.6, +1.5] | +5.0 (+3.4 to +6.6) [+5.0, +5.0] |
| +2 Flashfreeze, −2 Duress | +2.1 (+0.3 to +3.9) [+1.2, +2.9] | +6.6 (+4.7 to +8.4) [+6.0, +7.1] |
| +2 Day of Black Sun, −2 Duress | +2.1 (+0.1 to +4.1) [+1.6, +2.5] | +6.4 (+4.4 to +8.4) [+7.9, +4.9] |
| by hand: +2 Flashfreeze, +2 Day of Black Sun, +1 Deadly Cover-Up, −3 Duress, −2 Winternight Stories | +7.9 (+5.4 to +10.4) [+6.5, +9.2] | +13.8 (+11.2 to +16.3) [+13.9, +13.6] |

| Mono-Green's 60 | against Reanimator's main deck |
|---|---|
| main deck | 71.9% [70.9, 72.9] |
| default plan: +2 Test of Courage, −2 Sapling Nursery | −6.5 (−8.3 to −4.7) [−7.8, −5.2] |
| +2 Test of Courage, −2 Sazh's Chocobo | −3.8 (−5.7 to −1.9) [−4.2, −3.4] |
| all four Sapling Nursery out for 1 Mossborn Hydra, 2 Sandman, 1 Test of Courage | −3.8 (−5.9 to −1.7) [−3.5, −4.1] |

| 4c Control's 60 | against Mono-Green's main deck |
|---|---|
| default plan: +2 Day of Judgment, +1 Fire Magic, −3 Spell Snare | 29.6% [30.8, 28.5] |
| main deck | −6.4 (−8.2 to −4.5) [−6.5, −6.2] |
| default plan and +2 Flashfreeze, −2 Flashback | +1.1 (−0.7 to +2.8) [+0.6, +1.5] |
| that and +2 Beza, the Bounding Spring, −2 Together as One | +0.2 (−1.9 to +2.3) [+0.8, −0.4] |

(Mono-Green's default plan against 4c Control changes no card. Beza, the Bounding Spring is not among the cards the Standard card check verified.) The two runs agree in every row. What held up from the first, unpaired runs: a sensible plan is worth 6 to 8 points a post-board game to the spell deck against the other deck's main 60 (Reanimator's by hand 7.9, 4c Control's default plan 6.4), and Mono-Green's default plan against Reanimator costs it points. What did not hold up is single cards. The unpaired runs gave two Flashfreeze 6 points for Reanimator and two Day of Black Sun 5; on the same deals each is worth about 2 against Mono-Green's main deck, somewhere between nothing and 4.

How much Mono-Green's plan costs it has two answers here. Mono-Green's own table, where its lists share deals, says 6.5 points (4.7 to 8.3). The main-deck row of Reanimator's table says 2.3 (32.8% against 30.5%), across columns on different deals, so with a range of about −1 to +5.5. The two are a bit over two standard errors apart, which chance allows; weighted by their precision they put the cost at 5.5 points (4 to 7). Each swap of Reanimator's is worth 3 to 6 points more against Mono-Green's default plan than against its main deck (3.4, 4.5, 4.3 and 5.9 for the four rows, each ±2 to ±3.5 and all on the same sets of deals, so they are closer to one observation than to four).

A match can be put together from these as game 1 at the pairing's game-1 rate and up to two more games at one post-board rate. That leaves out that the loser of a game plays first in the next. From a 37% game 1, the spell side's share over all cross pairings, the spell side would have to win 54.5% of the post-board games to reach the public match rate of 48%. In these two pairings, against Mono-Green's main 60: Reanimator wins 30.5% of game 1s and its plan by hand gets it to 38.4% after, about 29% of matches against 39% public (272 matches); 4c Control wins 23.2% of game 1s on its main deck and 29.6% with its default plan, about 18.5% of matches against 42% public (164). Without any plan the same arithmetic gives 22% and 14%, so sideboarding closes about two fifths of the gap for Reanimator and a sixth for 4c Control. If Mono-Green boards by its default plan, Reanimator wins 46.6% of the post-board games and about 37% of matches, so part of a creature deck's edge in simulated matches can also be given away by its own plan.

Three flaws of the default plan showed up on the way. None is fixed here:

- Among cards of equal score it takes out the one with the highest printed mana value first. Sapling Nursery is printed at eight mana and costs two with six Forests, so Mono-Green cuts two copies against Reanimator for two Test of Courage, and that plan loses 6.5 points. The runs don't say how much of it is the cut and how much the card that comes in. The same two Test of Courage for two Sazh's Chocobo lose 3.8, and all four Nursery out for three creatures and one Test of Courage lose 3.8 as well; the default plan is 2.7 points worse than either (ranges −5.1 to −0.3 and −4.8 to −0.6). Every one of these lists both adds Test of Courage and cuts something, so the two can't be told apart from them.
- Day of Black Sun ("Each creature with mana value X or less loses all abilities until end of turn. Destroy those creatures.") is not read as a sweeper.
- A counterspell is scored by how many instants and sorceries the opponent plays, so Flashfreeze stays in the sideboard against Mono-Green. Two copies for two Duress were worth 2.1 points (+0.3 to +3.9) to Reanimator against Mono-Green's main deck and 6.6 (+4.7 to +8.4) against its default plan. For 4c Control two copies for two Flashback showed little or nothing (+1.1, −0.7 to +2.8). The rule dates from pilots that tapped out; the skilled pilot holds counterspells up.

**What the cards say.** `hillsim usage` now gives, for every card, the games with it in the kept hand and the share of those the deck won. 4c Control against Mono-Green over 1,200 games wins 21.1% and loses with 5.0 cards in hand on average (Mono-Green ends with 1.4). No card stands out as misplayed: every nonland card is within about 6 points of the deck's average in the kept hand (15% to 26%). A sweeper in the opening hand is worth 3 points (Day of Judgment 24%). Spell Snare is cast in 20% of the games it is drawn and is in hand at the end of 74% (it has one target in Mono-Green's deck). Jeskai Revelation is cast in half its games, on turn 7.8 of games that last 7 turns a side. The deck is run over before its cards come on line. Dimir Midrange against Mono-Green over 1,000 games (37.2%): Spell Snare in the kept hand 29%, the three lands that make no coloured mana or enter tapped 30% to 32%, We Say Thee Nay! 47%. Azorius Momo against Mono-Green over 1,000 games (27.2%): games last 5.4 turns a side, half a turn longer than Mono-Green needs against no opponent at all.

### What moved it a little

Three rule fixes found in the first round's traces were held back from the first pull request and measured here on the 11 development decks, on the final run's seeds (`2026-12-14-skilled-pilot/round2-dev-game1.json`: 55 pairings, 5,500 games, none unresolved, every replay check repeated, 7.1 minutes):

- **Tapping attackers before combat.** The policy now acts at the opponent's beginning of combat with a flash card that taps creatures, when the tap takes 3 or more damage out of the attack or a quarter of the pilot's life. Eddymurk Crab went from 74 of 361 casts on the opponent's turn to 223 of 383 (Izzet Spellementals against Mono-Green, 400 games each: 27.5% and 30.8%).
- **Engines that are not creatures.** An enchantment or artifact that pays again and again (Sapling Nursery) is worth more than its cost to the evaluation, as creatures already were.
- **Mana from permanents** counts for what one tap makes (Tablet of Discovery: two).

| | Merged pilot | With the rule fixes |
|---|---|---|
| Spell side against creature side, share of 3,000 games | 36.2% | 37.5% |
| Development cells, 30 days (18 cells): gap, error beyond noise, r, slope | 19.3, 20.7, 0.08, 0.07 | 18.8, 20.3, 0.16, 0.11 |
| Development cells, 60 days (41 cells): the same | 17.0, 18.3, 0.26, 0.17 | 15.6, 17.4, 0.33, 0.20 |
| 30 days with deck strengths out: error beyond noise, r, slope | 5.3, 0.37, 0.87 | 7.3, 0.41, 0.59 |
| 60 days with deck strengths out: the same | 4.0, 0.50, 0.71 | 2.9, 0.59, 0.69 |

The games are paired by seed, and over the 30 pairings the spell side gains 1.4 points with a standard error of 0.7. Izzet Spellementals, the Crab's deck, gains 3.2 points against its ten opponents; no deck moves by 2 points the other way. (The rows with deck strengths out take each deck's strength among the 11 development decks only, for both columns, so they differ from the table further up, where the final run's strengths are against all 16 opponents.) It is a small step: about two standard errors, and a tenth of the distance. The fixes stay in. Still not passing, and the held-out decks were not run in this round.

### What is left

The play itself over more than a turn: which threats a spell deck has to answer and which it can take, when to spend a sweeper, how much life it can pay for a card, and on the other side how a creature deck plays around those answers. A one-turn lookahead with a hand-set evaluation does not see that, and the same lookahead made deeper, wider, nested, better informed or reweighted did not see it either. Two readings fit everything above, and this round cannot tell them apart:

1. The pilot plays creature decks close to their potential and spell decks well below theirs. The spell decks have more decisions that get no lookahead at all (what to take with Stock Up or Consult the Star Charts is decided in the middle of an event, by mana value and lands needed) and more that turn on a plan several turns long.
2. The simulator's game 1 is nearer the truth than the gap suggests, and the public matches differ for reasons outside the games it plays: sideboard plans (a sixth to two fifths of it in the two pairings above), lists tuned to the field, who plays which deck.

A direct check would be recorded games of these pairings played by the team: how fast Mono-Green kills a spell deck there, and how often the spell deck stabilises.

## Third round: small fixes, and none of them moves the result

Two outside reviews of the pilot work named places where the pilot plays by a cruder rule than it should. One of their findings, that card swaps were compared without pairing, became `hillsim compare` and the corrected sideboard figures above. Four more were small enough to try in one round, and a third outside note added a fifth. Each fix that was kept was measured on the 11 development decks on the final run's seeds (55 pairings, 5,500 games a run), alone on top of the second-round pilot; the one left out was measured on top of same-named targets, in the round's first build. The held-out decks were scored once, at the end.

- **Same-named targets.** At a target choice the lookahead tried one of several permanents with one name, whatever their state, and cut the list to six before it merged the duplicates. It now tells permanents of one name apart once they differ (card or token, size, keywords, tapped, damage, counters, what is attached, new this turn, attacking or blocking) and merges before it cuts.
- **Land or spell first.** At the land drop the lookahead compared lands only. The fix also tried a card-drawing spell before the land, since it may find a better one, and the land first where the policy puts a spell before it. Left out; see below.
- **Keeps and bottoms by colour.** The keep rule counted lands and cheap spells and never asked whether those lands pay for those spells. A seven whose lands pay for none of its spells now goes back, and a cheap spell counts toward a two-land keep only if the hand's lands cast it. A land that fetches a basic land counts for the colours of the basic lands left in the library, and a card with an adventure or a second half for either of its costs. After a mulligan the land the hand can spare goes to the bottom, and a spell the hand's lands can't pay for goes a little sooner than its cost alone would send it.
- **The graveyard.** The evaluation saw nothing in it. A card with a use of its own from the graveyard (flashback, harmonize) is now worth part of a card. With a card in hand that brings creatures back, copies them or recasts spells, or one on the battlefield that does so again and again, the best card it can take is worth a third of its value: each such card by its own reach (its controller's graveyard or any, a limit in mana value where the text gives a number), and less while it is far from castable. The policy also returns a creature that returns itself when it has the mana. The one such card in these lists, Sandman, is a sideboard card, so no game-1 run plays it.
- **Mana count.** The rule that asks whether one more untapped mana changes what the hand can cast counted greedily, biggest spell first: with a three-drop and two two-drops in hand it saw no use for a fourth mana. It decides between an untapped and a tapped land, and whether to pay life for a land to enter untapped. It now takes the largest total of costs that fits.

Spell decks against creature decks:

| Build | Spell side, share of 3,000 games | Change against the second-round pilot, paired over the 30 pairings (standard error) |
|---|---|---|
| Second-round pilot (`round2-dev-game1.json`) | 37.5% | |
| Same-named targets alone | 37.5% | −0.0 (0.3) |
| Keeps and bottoms by colour alone | 37.4% | −0.1 (0.2) |
| The graveyard alone | 38.1% | +0.5 (0.4) |
| Mana count alone | 37.5% | −0.1 (0.1) |
| Final code: the four together (`round3-dev-game1.json`) | 37.7% | +0.2 (0.5) |

The four rows in the middle are scratch builds whose reports are not kept. The first and the last row reproduce from the repository.

**Land or spell first is left out.** It was measured on the first build of the round, on top of same-named targets: with every deck on it the spell side went from 37.4% to 35.9%, 1.5 points down (standard error 0.7). To see whether it is better play all the same, each development deck was given it alone against the other ten without it (11,000 games on the same deals). The deck that had it gained 0.2 points (0.4): the six spell decks lost 0.35 (0.55) and the five creature decks gained 0.9 (0.6). That comparison is only half paired. A pilot's lookahead draws its own deals by which of the two decks is named first, and the deck with the fix was always named first, so in half of the pairings the lookahead's deals differ from the run they are compared with. The half named in the same order gives −0.2 (0.4) and the other half +0.65 (0.7); the creature decks' gain is +0.3 (0.7) in the same order (14 pairings) and +1.2 (0.75) in the other (36). So it is no gain that can be told from noise for the deck that has it, and a step the wrong way for the calibration.

**The four stay**, because each replaces a rule that was wrong, not because they close the gap. None moves the spell side by an amount that can be told from noise, alone or together. The development cells score much as before; the row that moves most is the 30-day diagnostic with deck strengths taken out, which rests on 18 cells:

| Development cells | Second-round pilot | Third round |
|---|---|---|
| Spell side against creature side, share of 3,000 games | 37.5% | 37.7% |
| 30 days (18 cells): gap, error beyond noise, r, slope | 18.8, 20.3, 0.16, 0.11 | 17.4, 19.9, 0.09, 0.07 |
| 60 days (41 cells): the same | 15.6, 17.4, 0.33, 0.20 | 15.6, 17.2, 0.28, 0.18 |
| 30 days with deck strengths out: error beyond noise, r, slope | 7.3, 0.41, 0.59 | 3.0, 0.43, 1.26 |
| 60 days with deck strengths out: the same | 2.9, 0.59, 0.69 | 3.5, 0.53, 0.69 |

Each fix alone scores within a point of the second-round pilot's error beyond noise on either window (19.4 to 20.9 on the 30-day cells, 16.6 to 18.2 on the 60-day cells).

A deck's change against its ten opponents has a paired standard error of 0.7 to 1.6 points. Ten of the eleven decks moved by less than 2 points with the four fixes together. 4c Control lost 2.5 (1.6), most of it with the graveyard fix (1.8 down alone, with a standard error of 1.3). Played again against its ten opponents on other deals (2,000 games a build), it gained 0.9 (0.9) with the graveyard fix alone and 0.5 (1.3) with all four. That gain leans on one opponent (Dimir Reanimator, up 10.5 points; the other nine average −0.6). The two runs together put the four fixes at about −0.7 (1.0) for 4c Control, no loss that can be told from noise. A pilot still looks ahead at 30 decisions a game, none of the 5,500 games is unresolved and every replay check repeated.

**An independent review of the round** ran before the merge, on a first build of the three fixes. It found one bug that changed a result. The keep rule read a land that fetches a basic land as making no colour, so the two landfall decks (nine and eight such lands) sent back hands like three Fabled Passage and four green creatures. The first measurement of the keep rule had the spell side up 0.5 points (0.3): up 1.4 (0.45) against the two landfall decks and level, −0.1 (0.2), against the other three creature decks. That was the handicap and not better keeps. With fetch lands read right it is +0.3 (0.2) against the landfall decks and −0.4 (0.3) against the other three. The review also found four smaller faults. The text rule for what a card takes out of a graveyard read "activate only as a sorcery" and "whenever you cast an instant or sorcery spell" as instant and sorcery cards, and missed an ability a card gives to others in quotes (Case of the Uneaten Feast, four in Lifegain). The list of options dropped the last of more than six options that are not targets. The graveyard's worth pooled every card that digs, so one that reaches any graveyard lent that reach to the others, a limit in mana value was not read, and a digging card counted in full with no lands to cast it. And the write-up overstated what the own-deck check and the traces showed. All are fixed, with tests that fail without each fix. The text rule was then checked against all 2,762 entries of the card pool with "graveyard" in their text. Every number in this section is from the corrected code, except the land-or-spell-first figures and the first measurement of the keep rule quoted in this paragraph, which are from the first build (the keep rule there on top of land or spell first).

**A second review**, of those fixes, found no fault that changes a game in the development decks. It named edge cases in the text rule for what a card takes out of a graveyard: a dig done once as the card enters read as one that comes again, a limit in mana value taken from another clause of the line, a card only exiled from the other side's graveyard read as taken, and a count beside a take. It also found a prepare spell counted as a way to pay for a card in keeps, and one option too few when declining is the pick among many targets. These are fixed, with tests that fail without each fix. Of the 2,762 pool entries 17 changed their values, none of them a card in the 17 lists, and the development run plays the same 5,500 games after these fixes as before them (all 55 digests). The four runs of one fix each and the 4c Control check are from the build before this second set of fixes.

**All 17 decks** were then played once on the final code, with the final run's command and seeds (`2026-12-14-skilled-pilot/round3-game1.json`: 13,600 games, none unresolved, every replay check repeated, all 17 identical-list controls pass, 35 minutes). Beside the first round's final run, which is the last time the held-out decks were scored:

| Cells: gap, error beyond noise, r, slope | First round (`final-game1.json`) | Third round (`round3-game1.json`) |
|---|---|---|
| All, 30 days (34 cells), and favourite right | 20.0, 21.0, 0.40, 0.18, 5 of 6 | 19.9, 21.9, 0.37, 0.15, 4 of 6 |
| All, 60 days (82 cells), and favourite right | 19.9, 21.8, 0.16, 0.07, 14 of 19 | 20.0, 22.4, 0.13, 0.06, 14 of 19 |
| Development, 30 days (18 cells) | 19.3, 20.7, 0.08, 0.07 | 17.4, 19.9, 0.09, 0.07 |
| Development, 60 days (41 cells) | 17.0, 18.3, 0.26, 0.17 | 15.6, 17.2, 0.28, 0.18 |
| Held out, 30 days (16 cells) | 20.7, 21.3, 0.64, 0.22 | 22.6, 23.9, 0.57, 0.18 |
| Held out, 60 days (41 cells) | 23.3, 25.5, 0.09, −0.01 | 25.4, 27.4, 0.04, −0.03 |

Two rounds of fixes chosen on the development decks lie between the two columns. The development cells are 1.4 to 1.9 points of gap better, the held-out cells 1.9 to 2.1 points worse, and over all cells the gap has not moved. Whether the held-out cells' 2 points are noise or the cost of fixes chosen on other decks this run cannot say. Either way, what the two rounds gained on the development decks did not carry over to the decks nobody looked at.

Still not passing, and nothing in this round changes the reading under "What is left": the error is in play over more than a turn, and corrections to single rules do not reach it. Of the four fixes kept, the largest effect is half a point with a standard error nearly as large. Pilot work stops here again.

## What was built

- **Engine payment** (fork patch `harness/patches/0009`, in `engine/antikythera`): automatic payment spent mana sources first come first served, so a land that could make a needed colour went to generic mana and a castable spell was refused or paid for with the wrong lands. Payment now matches sources to coloured symbols exactly, and among plain lands keeps the ones the rest of the hand needs. 25 scenarios (`scenarios/m5/payment-color-matching.scn`), 7 of which fail on the engine before the change. Corpus 26,851 passed, 0 failed; Standard card check 376 passed, 0 failed, 0 skipped. Details in `docs/standard-card-check.md`, bug 6.
- **The skilled pilot** (`sim/src/profile.rs`, `policy.rs`, `eval.rs`, `search.rs`), the default for `hillsim run`: card roles from Oracle text, a rule policy for every decision kind, a hand-set evaluation, and a one-turn lookahead on four fresh deals of the hidden cards, with "keep the mana open" as an option. About 0.4 core-seconds a game. `sim/README.md` describes it.
- **A finding about every earlier study**: the first pilots took the engine's first option when dividing combat damage, so a blocked trampler dealt nothing to the player and a double-blocked attacker hit one blocker.
- **Per-pairing seeds**: every pairing used the same seeds before, so a deck drew the same hands against every opponent and its average over opponents was about 1.8 times less certain than its cells suggested.
- **Diagnostics**: `hillsim trace` (with `--explain` for what each lookahead weighed), `usage` (per card: seen, cast, when, stuck in hand), `cards`, `bench`, `analysis/versus.py` (two pilots on the same seeds), `analysis/calibrate.py`.
- **Tried and left off**: a position model fitted on 66,000 self-play games (74% of held-back positions called right, but level with the hand-set evaluation as a pilot: 50.3% over 1,320 games), a two-turn lookahead (47.4% over 880 games at twice the cost), per-deck evaluation weights and a clear-margin rule for overruling the policy (table above).

Added in the second round: the three rule fixes above, the check variants of the pilot (`skilled-no` with letters, `skilled-nest`, `-nestall`, `-nestboth`), `hillsim usage --overrules`, and the kept-hand win rate of every card in `hillsim usage`.

Added in the third round: the four rule fixes under "Third round" (same-named targets, keeps and bottoms by colour, the graveyard in the evaluation, the exact mana count), with the card roles they read (`again`, `digs` and `dig_cap` in `profile.rs`).

An independent review of the second round ran before its merge. It found no error in a reported number, and three ways the new rules read card text wrongly. The tap rule took "untap target creature", one mode among several and a tap behind another trigger for a tap on cast. It sent every target of such a card to the hardest hitter (Vibrant Outburst's damage as well as its tap). The mana count read "{G}, {W}, or {U}" as two mana, ignored an ability's own mana cost, and counted abilities a card gives to other permanents. All three are fixed, with tests that fail without each fix. The first fix at first dropped a card that is in a list: The Wondrous Wasp, whose entering trigger starts with a name of its own. The rerun of the development decks showed it in Dimir Midrange's ten pairings. After that the tap rule was checked against all 369 cards in the card pool with a tap in their text, and the mana count against the 556 that make mana. On the final code every game of the development run and of the fixed-list sideboard checks is the same as before the review (all 55 and all 14 digests), and the card tables of `hillsim usage` come out the same.

Two independent reviews (engine change, pilot and statistics) ran before the final runs; their findings are fixed and listed in the commit messages. The review of the statistics changed how r and the slope are computed (they depended on the order of the deck names, and the slope's reference ignored the simulator's own noise). That was corrected before any held-out result was read.

## Protocol

- Public data: MTGDecks win-rate matrix, 30-day and 60-day windows fetched 2026-12-14 (`sim/data/`). Cells with at least 20 matches. The 30-day window is the target; the 60-day window has six times the matches.
- Decks: the 17 MTGGoldfish lists of 2026-12-14 (`harness/decks/meta-2026-12-14`). Six were held out before any tuning: Azorius Control, Dimir Control, Izzet Mission, Jund Sacrifice, 4c Sacrifice, Mono-Red Aggro. A cell is held out if either deck is. No trace, card usage or matchup number of a held-out deck was looked at; the held-out cells were scored once, on the final code, as the summary numbers above. 4c Sacrifice and Jund Sacrifice share one public archetype and count as one cell. One exception, after that scoring: while reading the best-of-three report's layout in the second round, the first study in the file was printed, which is 4c Control against 4c Sacrifice (its game-1 and post-board counts). Nothing was tuned on it and no other held-out number was read; the second round's work is on development decks only.
- Statistics (`analysis/calibrate.py`): gap is the match-weighted mean difference; error beyond noise takes out the sampling error of both sources; r is around 50% and counts each cell from both sides; the slope is public log-odds on simulated log-odds through even odds, corrected for the simulator's own sampling noise. Thresholds were fixed before tuning.
- Development rounds: 11 decks, 55 pairings, 100 games a pairing, no sideboarding.

Development cells by round (v1 to v5 are rounds of pilot fixes; r1 adds the review fixes and per-pairing seeds; r2 adds engine worth, sweeper sizing and survival blocks; the final run is r2's pilot on other seeds with all 17 decks):

| Round | 30 days: gap | Error beyond noise | r | Slope | 60 days: gap | Error beyond noise | r | Slope | With deck strengths out, 60 days: error, r, slope |
|---|---|---|---|---|---|---|---|---|---|
| `pilot` (best of three) | 40.2 | 44.3 | −0.38 | −0.09 | 25.7 | 30.6 | 0.03 | −0.01 | 12.5, 0.16, 0.07 |
| v1 | 17.2 | 18.6 | 0.07 | 0.08 | 17.2 | 18.6 | 0.34 | 0.14 | 10.4, 0.43, 0.32 |
| v2 | 15.4 | 17.6 | 0.06 | 0.07 | 14.3 | 16.2 | 0.34 | 0.18 | 7.5, 0.41, 0.46 |
| v3 | 15.4 | 17.7 | 0.10 | 0.07 | 15.1 | 16.8 | 0.34 | 0.17 | 7.9, 0.42, 0.46 |
| v4 | 16.1 | 18.7 | 0.10 | 0.07 | 15.9 | 17.4 | 0.27 | 0.17 | 6.3, 0.38, 0.61 |
| v5 | 16.5 | 18.8 | 0.21 | 0.14 | 16.8 | 18.4 | 0.28 | 0.17 | 5.4, 0.45, 0.64 |
| r1 | 16.0 | 17.6 | 0.15 | 0.11 | 16.5 | 17.5 | 0.27 | 0.15 | 9.7, 0.40, 0.34 |
| r2 | 15.4 | 17.8 | 0.15 | 0.11 | 16.9 | 17.7 | 0.26 | 0.16 | 7.4, 0.43, 0.48 |
| final | 19.3 | 20.7 | 0.08 | 0.07 | 17.0 | 18.3 | 0.26 | 0.17 | 6.4, 0.44, 0.56 |
| second round, final run's seeds | 18.8 | 20.3 | 0.16 | 0.11 | 15.6 | 17.4 | 0.33 | 0.20 | 2.9, 0.59, 0.69 (strengths among the 11 decks; the final run on that footing: 4.0, 0.50, 0.71) |

The first round did nearly all of it. Rounds v2 to r2 fixed real misplays without moving the total: the rounds differ by no more than the same pilot does on other seeds (r2 and the final run: 4 points of gap on the 30-day cells, 0.1 on the 60-day cells).

## The final runs

`hillsim run` on all 17 lists, commit `cb83474e` (engine `bd2c2009`), `--seed 1001`, 4 cores.

- **Game 1** (`2026-12-14-skilled-pilot/final-game1.json`): `--unit game1 --pairs 50 --board none --controls 400`. 136 pairings, 13,600 games, none unresolved, every replay check repeated, 40 minutes. 16 of 17 identical-list controls pass; Dimir Control's failed (seat 0 won 44.0% of 400), and passed when played again on other seeds with three times the games (49.7% of 1,200, `--seed 5001`, `control-dimir-control-rerun.json`), so it reads as the one in twenty that fails by chance.
- **Game 1 again after the third round** (`2026-12-14-skilled-pilot/round3-game1.json`): the same command on the sources of commit `11369437`. 136 pairings, 13,600 games, none unresolved, every replay check repeated, 35 minutes, all 17 controls pass. Scores are under "Third round".
- **Best of three** (`2026-12-14-skilled-pilot/final-bo3.json`): `--unit bo3 --pairs 30 --board default --controls 0`. 136 pairings, 8,160 matches (20,079 games), none unresolved, every replay check repeated, 47 minutes. Sideboarding is by the default plans (roles read from Oracle text; no guides). With 60 matches a pairing it is noisier than the game-1 run, and it scores no better:

| Cells | 30 days: gap, error beyond noise, r, slope, favourite | 60 days: gap, error beyond noise, r, slope, favourite |
|---|---|---|
| All | 20.5, 22.4, 0.26, 0.12, 4 of 6 | 20.1, 21.9, 0.14, 0.05, 12 of 19 |
| Development | 22.3, 24.6, −0.18, −0.08, 1 of 3 | 17.5, 18.8, 0.12, 0.10, 7 of 11 |
| Held out | 18.5, 19.7, 0.60, 0.25, 3 of 3 | 23.3, 25.3, 0.15, 0.01, 5 of 8 |

  With deck strengths taken out, error beyond noise is 12.4 (30 days) and 12.0 (60 days) over all cells. Sideboarding narrows the distance between creature decks and spell decks a little and does not close it. Against development opponents Mono-Green Landfall wins 67% of game 1s and 58% of post-board games, and Izzet Spellementals 45% and 55% (600 and about 900 games each, so about ±4 points); the other nine development decks move by 6 points or less. Mono-Green still wins 67% of those matches, Selesnya Landfall 70% and Selesnya Michelangelo 66%. The player who starts wins 51.0% of games here against 54.9% in the game-1 run; after game 1 the loser of the last game starts, so the weaker side starts more often.

## What to do next

Rewritten after the second round. The first version put "make the policy's play of an imagined turn as good as the pilot's real one" on top; that was tried and changes nothing. Pilot work is paused as of 2026-12-14, and this list is where it would pick up.

1. **Decide what the simulator is for.** Comparisons inside one archetype under the same pilot (a card swap, a sideboard plan, a list against its own variant) are open now: a deck's overall strength in the simulator cancels there. `hillsim compare` plays such lists on the same deals. Matchup rates between archetypes are not open, and nothing cheap is left that would get them there.
2. **If matchup rates stay the goal, the pilot has to learn the play from games.** More rules moved the spell decks by a point or two a round, and every way of searching harder on top of the present policy and evaluation was level. What has not been tried is a policy and an evaluation trained on the simulator's own games, so that a plan longer than a turn gets credit, or one that imitates the team's recorded games once there are enough of them. That is a project of its own, not a round.
3. **Check game 1 against recorded team games** of a few pairings (kill turn, how often the spell deck stabilises). It is the only way to tell the two readings in "What is left" apart, and it says whether point 2 is worth its cost.
4. **Sideboarding.** Fix the three flaws of the default plan, use frozen guides where the team has them, and score best of three again. In the two pairings checked it is worth 5 to 7 points of match rate to the spell deck.
5. **More games a pairing** once something moves: at 100 games a cell's own range is ±8 to 10 points, as large as the public data's.
6. **Small known gaps**: converge payment with restricted mana; card selection by what the board calls for; a creature tapped for mana (Springleaf Drum) when it should stay back to block; which land to play gives a land that fetches a basic no credit for the colour it finds; a colourless symbol ({C}) counts as paid by any land in keeps; a second use from the graveyard that is a trigger or is only open for a turn (mayhem) is not read.

Not worth more time: a deeper or wider lookahead, a lookahead inside the lookahead, reweighting the evaluation by deck, a fitted evaluation of the present kind.

Until a pilot passes, the simulator's use is comparisons inside one archetype under the same pilot, and not matchup rates between archetypes.

## Reproduce

```
cd sim && cargo build --release
D=../harness/decks/meta-2026-12-14
./target/release/hillsim run $D/*.txt --unit game1 --pairs 50 --seed 1001 --board none --controls 400 --trust ../harness/card-trust/standard.tsv --out final-game1.json
python3 analysis/calibrate.py data/mtgdecks-standard-30d-2026-12-14.txt final-game1.json --set all
python3 analysis/calibrate.py data/mtgdecks-standard-60d-2026-12-14.txt final-game1.json --set held
./target/release/hillsim run $D/*.txt --unit bo3 --pairs 30 --seed 1001 --board default --controls 0 --trust ../harness/card-trust/standard.tsv --out final-bo3.json
```

The second round's development run and checks:

```
./target/release/hillsim run $D/{4c-control,azorius-momo,boros-momo,dimir-midrange,dimir-reanimator,izzet-prowess,izzet-spellementals,lifegain,mono-green-landfall,selesnya-aggro,selesnya-landfall}.txt --unit game1 --pairs 50 --seed 1001 --board none --controls 0 --trust ../harness/card-trust/standard.tsv --out round2-dev-game1.json
python3 analysis/calibrate.py data/mtgdecks-standard-60d-2026-12-14.txt round2-dev-game1.json --set dev
./target/release/hillsim run $D/4c-control.txt $D/mono-green-landfall.txt --unit game1 --pairs 50 --seed 1 --board none --controls 0 --pilot-for 4c-control=skilled-nestboth --out nest.json
./target/release/hillsim usage $D/4c-control.txt $D/mono-green-landfall.txt --games 1200 --seed 7
./target/release/hillsim usage $D/4c-control.txt $D/mono-green-landfall.txt --games 100 --seed 1 --overrules
```

The third round's two reports are the first command above and the development run, on the sources of commit `11369437`, written to `round3-game1.json` and `round3-dev-game1.json`. The runs of one fix each are scratch builds on the second-round pilot's sources with files of commit `4e1621ed` put in: `search.rs` for same-named targets, `policy.rs` and `profile.rs` for keeps, `profile.rs` and `eval.rs` for the graveyard, and the function `best_use` alone for the mana count.

The two tables in "What it is not" are 100-game runs like the `nest.json` line, with `--pilot-for` naming the variant for one deck or both. The hidden-information and weight checks ran on scratch builds of the merged pilot (commit `c9d1b4a9`) that are not in the code. The fixed-list sideboard checks are `hillsim compare` runs over the lists in `2026-12-14-skilled-pilot/paired/lists/`, each list a 60 after sideboarding (from the `paired` folder, with `hillsim` on the path and `T` the card trust file):

```
hillsim compare lists/reanimator-{main,default,flashfreeze,blacksun,byhand}.txt --vs lists/green-main.txt lists/green-default.txt --pairs 400 --trust $T --out reanimator.json
hillsim compare lists/green-{main,default,toc-for-chocobo,no-nursery}.txt --vs lists/reanimator-main.txt --pairs 400 --trust $T --out green.json
hillsim compare lists/4c-{default,main,flashfreeze,beza}.txt --vs lists/green-main.txt --pairs 400 --trust $T --out 4c.json
```

The reports in `paired/first-run/` are the same three commands without `--trust` at commit `f09d5bc6`, where `compare` took its seeds another way. They reproduce from that commit; the current code plays the same lists on other deals.

`--set held` prints per-deck rows for the held-out decks. Anyone who tunes a pilot after reading them has to say so; from then on those decks are development decks.
