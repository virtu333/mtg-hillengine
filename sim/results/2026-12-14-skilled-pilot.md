# Skilled pilot: calibration against public matchup results, 2026-12-14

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

The lookahead is worth about as much to each side, and more of it, a longer one, a differently weighted one or a more cautious one does nothing for the control deck. (The last two were tried on a scratch build and are not in the code.) What the lookahead can't repair is the rule policy underneath: it proposes the options, and it plays both seats in every imagined future. A deck whose turns are "play a land, cast the biggest creature, attack if it is safe" is played close to its potential. A deck that has to choose which threat to answer, when to sweep, when to ramp and when to hold mana is not.

Seen in traces of lost games (development decks only), things a good player would do differently:

- The opponent's imagined turn is played by the policy alone, which sequences worse than the opponent really does (Icetill Explorer before the fetch land, which loses a landfall). The same deal plays out differently after different options, and that moves a comparison by more than the options differ. One example: Jeskai Revelation returned a Forest to its owner's hand against two Sapling Nurseries, because the line that returned a Nursery happened to meet a better-sequenced opponent in two of three deals.
- Creatures with flash that tap attackers are cast on the pilot's own turn: Eddymurk Crab on the opponent's turn in 4 of 39 casts, Floodpits Drowner in 7 of 35. The policy never acts at the opponent's beginning of combat, the last moment to tap a creature before it attacks.
- A repeating enchantment (Sapling Nursery) is worth its mana cost to the evaluation; only creatures get the bonus for being an engine. Removal went to the vehicle beside it.
- Together as One was cast for three colours when Great Hall of the Biblioplex could have paid a fourth: converge payment doesn't seem to reach for restricted mana.

Other measurements from the final run: the player who starts wins 54.9% of 13,595 decided games; a game lasts 15.5 turns counting both players' turns, so games are short; the three green creature decks won about 70% of their games on the play and about 55% on the draw in a development run.

## What was built

- **Engine payment** (fork patch `harness/patches/0009`, in `engine/antikythera`): automatic payment spent mana sources first come first served, so a land that could make a needed colour went to generic mana and a castable spell was refused or paid for with the wrong lands. Payment now matches sources to coloured symbols exactly, and among plain lands keeps the ones the rest of the hand needs. 25 scenarios (`scenarios/m5/payment-color-matching.scn`), 7 of which fail on the engine before the change. Corpus 26,851 passed, 0 failed; Standard card check 376 passed, 0 failed, 0 skipped. Details in `docs/standard-card-check.md`, bug 6.
- **The skilled pilot** (`sim/src/profile.rs`, `policy.rs`, `eval.rs`, `search.rs`), the default for `hillsim run`: card roles from Oracle text, a rule policy for every decision kind, a hand-set evaluation, and a one-turn lookahead on four fresh deals of the hidden cards, with "keep the mana open" as an option. About 0.4 core-seconds a game. `sim/README.md` describes it.
- **A finding about every earlier study**: the first pilots took the engine's first option when dividing combat damage, so a blocked trampler dealt nothing to the player and a double-blocked attacker hit one blocker.
- **Per-pairing seeds**: every pairing used the same seeds before, so a deck drew the same hands against every opponent and its average over opponents was about 1.8 times less certain than its cells suggested.
- **Diagnostics**: `hillsim trace` (with `--explain` for what each lookahead weighed), `usage` (per card: seen, cast, when, stuck in hand), `cards`, `bench`, `analysis/versus.py` (two pilots on the same seeds), `analysis/calibrate.py`.
- **Tried and left off**: a position model fitted on 66,000 self-play games (74% of held-back positions called right, but level with the hand-set evaluation as a pilot: 50.3% over 1,320 games), a two-turn lookahead (47.4% over 880 games at twice the cost), per-deck evaluation weights and a clear-margin rule for overruling the policy (table above).

Two independent reviews (engine change, pilot and statistics) ran before the final runs; their findings are fixed and listed in the commit messages. The review of the statistics changed how r and the slope are computed (they depended on the order of the deck names, and the slope's reference ignored the simulator's own noise). That was corrected before any held-out result was read.

## Protocol

- Public data: MTGDecks win-rate matrix, 30-day and 60-day windows fetched 2026-12-14 (`sim/data/`). Cells with at least 20 matches. The 30-day window is the target; the 60-day window has six times the matches.
- Decks: the 17 MTGGoldfish lists of 2026-12-14 (`harness/decks/meta-2026-12-14`). Six were held out before any tuning: Azorius Control, Dimir Control, Izzet Mission, Jund Sacrifice, 4c Sacrifice, Mono-Red Aggro. A cell is held out if either deck is. No trace, card usage or matchup number of a held-out deck was looked at; the held-out cells were scored once, on the final code, as the summary numbers above. 4c Sacrifice and Jund Sacrifice share one public archetype and count as one cell.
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

The first round did nearly all of it. Rounds v2 to r2 fixed real misplays without moving the total: the rounds differ by no more than the same pilot does on other seeds (r2 and the final run: 4 points of gap on the 30-day cells, 0.1 on the 60-day cells).

## The final runs

`hillsim run` on all 17 lists, commit `cb83474e` (engine `bd2c2009`), `--seed 1001`, 4 cores.

- **Game 1** (`2026-12-14-skilled-pilot/final-game1.json`): `--unit game1 --pairs 50 --board none --controls 400`. 136 pairings, 13,600 games, none unresolved, every replay check repeated, 40 minutes. 16 of 17 identical-list controls pass; Dimir Control's failed (seat 0 won 44.0% of 400), and passed when played again on other seeds with three times the games (49.7% of 1,200, `--seed 5001`, `control-dimir-control-rerun.json`), so it reads as the one in twenty that fails by chance.
- **Best of three** (`2026-12-14-skilled-pilot/final-bo3.json`): `--unit bo3 --pairs 30 --board default --controls 0`. 136 pairings, 8,160 matches (20,079 games), none unresolved, every replay check repeated, 47 minutes. Sideboarding is by the default plans (roles read from Oracle text; no guides). With 60 matches a pairing it is noisier than the game-1 run, and it scores no better:

| Cells | 30 days: gap, error beyond noise, r, slope, favourite | 60 days: gap, error beyond noise, r, slope, favourite |
|---|---|---|
| All | 20.5, 22.4, 0.26, 0.12, 4 of 6 | 20.1, 21.9, 0.14, 0.05, 12 of 19 |
| Development | 22.3, 24.6, −0.18, −0.08, 1 of 3 | 17.5, 18.8, 0.12, 0.10, 7 of 11 |
| Held out | 18.5, 19.7, 0.60, 0.25, 3 of 3 | 23.3, 25.3, 0.15, 0.01, 5 of 8 |

  With deck strengths taken out, error beyond noise is 12.4 (30 days) and 12.0 (60 days) over all cells. Sideboarding narrows the distance between creature decks and spell decks a little and does not close it. Against development opponents Mono-Green Landfall wins 67% of game 1s and 58% of post-board games, and Izzet Spellementals 45% and 55% (600 and about 900 games each, so about ±4 points); the other nine development decks move by 6 points or less. Mono-Green still wins 67% of those matches, Selesnya Landfall 70% and Selesnya Michelangelo 66%. The player who starts wins 51.0% of games here against 54.9% in the game-1 run; after game 1 the loser of the last game starts, so the weaker side starts more often.

## What to do next

In order of expected effect on the error above:

1. **Make the policy's play of an imagined turn as good as the pilot's real one.** Today the lookahead compares options through futures that a weaker player plays out. Options: let the imagined opponent take its own lookahead at one or two decisions a turn, or fix the sequencing rules the traces show (fetch land before the second land drop, land before a spell that counts lands), or override the policy only when an option is better on every deal.
2. **Teach the policy the plans of the decks it plays worst**, with `usage` and traces as in rounds v1 to v5: tapping attackers before combat, engines that are not creatures, chaining cheap spells into cost reductions (Spellementals, Prowess), flicker value (both Momo decks), the graveyard (Reanimator). This is deck knowledge a player brings, and the place where recorded team games could teach it once there are enough of them.
3. **Small engine and evaluation gaps** from the list above: converge with restricted mana, engine worth for non-creatures.
4. **More games a pairing** (400 or more) once a round looks better: at 100 the simulator's own noise is as large as the public data's.

Until a pilot passes, the simulator's use is comparisons inside one archetype under the same pilot (a card swap, a sideboard plan), where a deck's overall strength in the simulator cancels, and not matchup rates between archetypes.

## Reproduce

```
cd sim && cargo build --release
D=../harness/decks/meta-2026-12-14
./target/release/hillsim run $D/*.txt --unit game1 --pairs 50 --seed 1001 --board none --controls 400 --trust ../harness/card-trust/standard.tsv --out final-game1.json
python3 analysis/calibrate.py data/mtgdecks-standard-30d-2026-12-14.txt final-game1.json --set all
python3 analysis/calibrate.py data/mtgdecks-standard-60d-2026-12-14.txt final-game1.json --set held
./target/release/hillsim run $D/*.txt --unit bo3 --pairs 30 --seed 1001 --board default --controls 0 --trust ../harness/card-trust/standard.tsv --out final-bo3.json
```

`--set held` prints per-deck rows for the held-out decks. Anyone who tunes a pilot after reading them has to say so; from then on those decks are development decks.
