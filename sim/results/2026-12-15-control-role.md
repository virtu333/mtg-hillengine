# An outside review of the pilot, and a control deck's role (2026-12-15)

Exploratory. An outside review of the skilled pilot was checked against the code, and Dave asked whether play styles could change with the deck's archetype. He chose to build that: a role read from the list, and the review's quick fixes for control decks, each measured and kept only if it helps. This is what was tried, what was kept and what it is worth.

## Summary

- Every claim the review makes about the code is accurate.
- The pilot now reads each deck's role from its list (`src/role.rs`). A list with at most 10 creatures is a control deck: 4c Control among the development decks, Azorius Control and Izzet Mission among the held-out ones.
- A control deck's rule policy has four more rules (`policy.rs`, `control`): a sweeper on its own turn waits for half as much again unless the board would kill within three attacks; an instant that draws waits for the opponent's end step once this turn's land is played; mana left at the opponent's end step goes into a land's ability that finds a card, or into one that makes the land a creature for good.
- Three more were tried and left out: sweeping for any gain to stay alive (no change), instant removal held for the opponent's turn (−1.1 points), and a mulligan rule (it changed nothing: the deck already counted as land-heavy). The counterspell threshold has nothing to change on 4c Control.
- **For the rule policy alone (`skilled-fast`) the four rules are worth a lot.** 4c Control wins 36.2% of its games against the five creature decks with them and 29.9% without (+6.3 points), and 55.6% against the other five spell decks, from 45.6% (+9.9). That is 10,000 games each way on each side.
- **For the default pilot they change nothing that can be measured.** 4c Control wins 39.4% of 6,000 games against the creature decks with them and 39.4% without (standard error of the difference 0.9 points), and 53.2% against the other spell decks, from 52.7%. Its lookahead already makes most of these plays, and where a rule says "wait" the lookahead still tries the play and takes it.
- It does play two positions better: it uses Cori Mountain Monastery with mana that would go unused (0 of 100 seeds before, 100 now), and it holds Consult the Star Charts for the end step with a counterspell in hand (8 of 100 before, 90 now).
- So this is the rule policy caught up with the lookahead for control decks, and a switch for later role work. It is not a calibration gain. All 17 decks were then scored once against the public data: nothing passes, and the held-out gap is 21.9 points on the 30-day cells (22.6 last round) and 24.2 on the 60-day cells (24.9).
- `skilled-noR` is the pilot without the role. It plays the same games as the default pilot did before, on all 55 development pairings.

## The review's claims

The review is a read of the pilot's code with suggestions ranked by cost. Each claim checked (main at `d2a4562c`):

| Its claim | In the code |
| --- | --- |
| "Keep the mana open" is only offered with an instant in hand, and a pass in the lookahead does not hold a sorcery back | True: `search.rs` adds the hold options only with a non-land card that can be cast at instant speed |
| A lookahead ends at the pilot's next turn; lethal next turn costs 8 points and a sweeper in hand earns nothing | True (`eval.rs`) |
| On its own turn the policy casts targeted removal and card draw at once | True: `Timing::Main` scores removal 8 plus and draw 7 plus |
| In response the policy knows only counterspells and protection; at their attack only fast sweepers and fast removal on an attacker | True |
| Every land ability that isn't a fetch scores −1 | True (`ability_score`) |
| Counterspells fire at mana value 2, a creature or a planeswalker | True |
| A sweeper is cast when theirs − ours beats 1.5 + 0.8 × cost | True (`sweep_gain`) |
| A seven is sent back only when the lands pay for no spell | True (`keeps`) |
| Castability ignores colours | True (`best_use`) |
| Decisions in the middle of an event get no lookahead | True, about one in ten |
| The default sideboard plan has three flaws; 4 uniform deals; move generation about 40% of run time | True |

What the pilot did by role before this: nothing at the level of the deck. Cards have roles (`profile.rs`), the evaluation reads the race, and `board.rs` reads the opposing list as aggressive or controlling for sideboarding only.

## The role

`role::of` counts the cards a player owns, in every zone, as printed: at most 10 creatures among at least 25 nonland cards is a control deck; 16 or more creatures with a mean mana value of 2.8 or less is an aggressive deck; anything else is midrange. These are the thresholds `board.rs` reads an opponent by. The pilot knows both lists, and the roles are read once a game. `hillsim cards LISTS` prints the role of each list.

Of the 17 registered lists, three read as control: 4c Control (no creatures), Azorius Control (one) and Izzet Mission (none, at a mean mana value of 1.6). Dimir Control does not: its list has 19 creatures. Only the control role has rules so far. The aggressive role is read and does nothing.

With one control deck among the 11 development decks, a rule for the role is close to a rule for that deck. The held-out score below is the only check on the other two.

## What was tried, on the rule policy alone

Each rule was a letter on a trial pilot, applied to 4c Control only, against the five creature decks: 10,000 games a deck with the rule policy alone on both sides (`skilled-fast`), same seeds. 4c Control wins 30.1% without any of them. The standard error of a difference is 0.3 points over the five decks and 0.6 for one.

| Rule for a control deck | Change | By deck (Mono-Green, Selesnya Landfall, Selesnya Aggro, Lifegain, Boros Momo) | |
| --- | ---: | --- | --- |
| A land becomes a creature for good with mana left at their end step (Great Hall of the Biblioplex) | +3.6 | +1.5, +1.1, +1.6, +6.5, +7.1 | kept |
| A land's ability finds a card with mana left at their end step (Cori Mountain Monastery) | +1.3 | +0.9, +0.8, +0.6, +2.1, +1.9 | kept |
| An instant that draws waits for their end step | +0.8 | +0.4, +0.6, +0.5, +1.1, +1.7 | kept, with an exception |
| A sweeper waits for half as much again, unless the board would kill within three attacks | +0.7 | +0.5, +0.6, +0.4, +0.4, +1.4 | kept |
| A sweeper is cast for any gain when the board would kill within three attacks | −0.1 | 0.0, 0.0, 0.0, 0.0, −0.3 | left out |
| Instant removal that doesn't go by size waits for their turn, unless an engine is in sight | −1.1 | 0.0, −0.2, −1.7, −0.1, −3.7 | left out |
| Mulligans as a land-heavy deck | 0.0 | | left out: 26 lands of 60 already count as land-heavy |

Together the four kept rules are +5.5 points (two +2.0, three +2.7), and +5.4 on other seeds. The draw rule's exception came after the table: the draw is cast on the pilot's own turn while this turn's land is still to be found. On the other seeds the rule is +0.7 without the exception and +0.8 with it.

The review's counterspell threshold has nothing to change here. 4c Control's counterspells are Spell Snare and No More Lies, which are right to use early. Hard counterspells are in held-out decks only, so a threshold for them could not be tested without tuning on those decks.

## On the default pilot

The same letters on the default pilot, 4c Control against the five creature decks, 1,200 games a deck (6,000 in all, standard error of a difference 0.9 points). 4c Control wins 39.4% without them.

| Trial | Change |
| --- | ---: |
| The land ability that finds a card | +0.1 |
| The four kept rules | +0.1 |
| The sweeper's wait made to hold for the lookahead too (the play is not offered to it) | +0.3 |
| The draw's wait made to hold for the lookahead too | 0.0 |

Nothing. The reasons are in what the lookahead does with a rule:

- **It already makes the play.** With five lands free at the opponent's end step the default pilot made Great Hall a creature on 100 of 100 seeds before this change. The rule policy alone did it on none.
- **It overrules a "wait".** The lookahead tries every option the policy scores above −50, so a rule that says "not now" (−1) lowers the play in a tie and no more. In 100 games against Mono-Green the lookahead chose something else than the policy at 348 of 2,543 priority decisions of 4c Control (`hillsim usage --overrules`, the final code). The most common: the policy would cast Jeskai Revelation, Stock Up or Inevitable Defeat and the lookahead keeps the mana open (80 times), and the policy would pass in response and the lookahead casts Jeskai Revelation, Inevitable Defeat or Fire Magic (61). The pilot already plays at instant speed.
- **Where the rule breaks a tie, the play changes.** The Monastery's card is worth nothing to the evaluation, so "activate" and "pass" tie and the rule decides. That is the one position of the earlier set that changes.

Making a "wait" hold for the lookahead as well was tried for the sweeper and the draw (the two trials above) and did not help, so the rules stay advice to the lookahead.

### The final code

The default pilot against the pilot without the role (`skilled-noR`), every deck on the same pilot, 4c Control's 1,200 games against each development deck (`control.*.json`):

| Against | Without the role | With it | Change |
| --- | ---: | ---: | ---: |
| Mono-Green Landfall | 22.3% | 22.1% | −0.3 |
| Selesnya Landfall | 27.2% | 27.9% | +0.8 |
| Selesnya Aggro | 32.2% | 32.5% | +0.3 |
| Lifegain | 52.0% | 51.9% | −0.1 |
| Boros Momo | 63.4% | 62.6% | −0.8 |
| **The five creature decks** (6,000 games) | **39.4%** | **39.4%** | **0.0** (standard error 0.9) |
| Azorius Momo | 57.8% | 59.5% | +1.7 |
| Dimir Midrange | 53.8% | 53.4% | −0.4 |
| Dimir Reanimator | 53.7% | 53.7% | 0.0 |
| Izzet Prowess | 45.2% | 46.4% | +1.3 |
| Izzet Spellementals | 52.9% | 53.1% | +0.2 |
| **The five other spell decks** (6,000 games) | **52.7%** | **53.2%** | **+0.5** (standard error 0.9) |

In these runs the opponent's lookahead also imagines the control deck playing by its rules, which the trials above did not have.

For the rule policy alone, all 55 development pairings at 2,000 games each (`dev-fast-off.json`, `dev-fast.json`):

| Against | Without the role | With it | Change |
| --- | ---: | ---: | ---: |
| Mono-Green Landfall | 20.2% | 23.2% | +2.9 |
| Selesnya Landfall | 23.6% | 26.9% | +3.3 |
| Selesnya Aggro | 23.4% | 26.0% | +2.6 |
| Lifegain | 37.0% | 47.8% | +10.7 |
| Boros Momo | 45.3% | 57.0% | +11.6 |
| **The five creature decks** (10,000 games) | **29.9%** | **36.2%** | **+6.3** (standard error 0.6) |
| Azorius Momo | 49.5% | 58.6% | +9.1 |
| Dimir Midrange | 52.6% | 61.5% | +8.9 |
| Dimir Reanimator | 34.8% | 43.8% | +9.0 |
| Izzet Prowess | 48.5% | 52.3% | +3.9 |
| Izzet Spellementals | 42.8% | 61.6% | +18.9 |
| **The five other spell decks** (10,000 games) | **45.6%** | **55.6%** | **+9.9** (standard error 0.7) |

No other deck's games change: the other 45 pairings have the same digests in both reports. In the trials against the creature decks most of the gain was Great Hall of the Biblioplex as a creature (+3.6 of +5.5), which the rule policy never made before and which is the deck's only creature. The gain against the spell decks was not split by rule. Over all six spell decks against the creature decks the rule policy's share goes from 32.1% to 33.1%.

The usual table of the 11 development decks, 5,500 games a run on the earlier rounds' seeds (`dev-game1-off.json`, `dev-game1.json`): the spell decks win 38.1% of their 3,000 games against the creature decks with the role and 38.5% without. Only 4c Control's ten pairings have other games, and its 500 games against the creature decks (41.2% and 43.6%) are too few to read; the table above has twelve times as many. Without the role, all 55 pairings have the digests of the archived run of before (`2026-12-15-control-seat-study/dev-game1.json`).

## Positions

`positions/control-role.pos` has five positions, with the registered lists as libraries. Seeds passed of 100:

| Position | Rules alone, no role | Rules alone | Default, no role | Default |
| --- | ---: | ---: | ---: | ---: |
| Great Hall becomes a creature at their end step (judgement) | 0 | 100 | 100 | 100 |
| An instant that draws waits for their end step | 0 | 100 | 8 | 90 |
| Day of Judgment waits for more than one small creature (judgement) | 0 | 100 | 0 | 0 |
| A control deck still digs for the land it lacks | 100 | 100 | 100 | 100 |
| Day of Judgment at once when the board would kill | 100 | 100 | 100 | 100 |

The last two are the rules' exceptions: they are there so a rule that forgets its exception fails. The default pilot casts Day of Judgment on a lone Sazh's Chocobo at 20 life with the rule and without it. That is the "wait" its lookahead overrules.

With "Cori Mountain Monastery with mana that would go unused" from the second play study (0 to 100 for both pilots), the whole set of 85 positions: the default pilot passes 82% of seeds, 65 positions on every seed, 6 on some and 14 on none (without the role 80%: 64, 6, 15). The rule policy alone passes 68%, 58 positions on every seed (64% and 54 without). Without the role both pilots give the earlier results on the earlier 80 positions, position by position.

`hillsim positions` plays the other seat with `skilled`, which now has the role. To repeat an earlier result exactly, give `--foe skilled-noR` with `--pilot skilled-noR`.

## What an independent review changed

A reviewer was given the commit and not this write-up. It found no wrong condition in the rules and confirmed, against a build of the commit before, that `skilled-noR` and `skilled-fast-noR` play the same games as the earlier pilots. What it did find:

- **A land's card-finding ability fired whatever it cost.** Fountainport ("{2}, {T}, Sacrifice a token: Draw a card") had a control deck's rule policy sacrifice its only creature token. The rule now asks that mana is all the ability costs.
- **The role missed cards on the stack and phased out,** and was read again in every lookahead for the other seat. It now counts them, and both seats are read once a game.
- **"A sweeper in hand" kept a land a land under any sweeper.** Fire Magic's 3 damage does not kill a 2/4. The rule now asks whether the sweeper would kill the creature the land becomes.
- **Five conditions had no test.** Each of seven now has one that fails when the condition is switched off (`positions.rs`, `the_control_rules_keep_to_their_limits` and `a_control_deck_plays_by_its_role`).
- **Two positions said more than was true.** "A control deck still digs" had Consult the Star Charts at one mana (it costs two) and a counterspell in hand that the dig left closed; it now has nothing else to cast. "Great Hall becomes a creature" is marked `judgement`: the deck has sweepers.
- A clause of the draw rule (a land in hand) could never matter, since the policy plays a land first. It is gone.

It also pointed out that the default pilot fails the sweeper position with the rule, which is the finding above, and that Izzet Mission reads as control at a mean mana value of 1.6. The role keeps the one threshold it shares with `board.rs`; a second one set after reading a held-out list would be tuning on it.

## The held-out decks

All 17 decks were played once on the final code, with the earlier rounds' command and seeds (`2026-12-15-control-role/game1.json`: 13,600 games, none unresolved, every replay check repeated, 38 minutes). The rules were chosen on the development runs above before this run was read, and the held-out cells were scored once, as summary lines. The last round's run is from before the land-order fix and the role, so the two columns differ by both:

| Cells: gap, error beyond noise, r, slope | Last round (`2026-12-15-fitted-evaluation/game1.json`) | This round (`game1.json`) |
|---|---|---|
| All, 30 days (34 cells), and favourite right | 19.6, 21.3, 0.43, 0.18, 5 of 6 | 19.8, 21.4, 0.42, 0.17, 5 of 6 |
| All, 60 days (82 cells), and favourite right | 20.5, 22.3, 0.16, 0.07, 15 of 19 | 20.6, 22.3, 0.17, 0.07, 15 of 19 |
| Development, 30 days (18 cells) | 16.8, 18.6, 0.19, 0.12 | 17.8, 20.0, 0.18, 0.11 |
| Development, 60 days (41 cells) | 16.9, 17.8, 0.29, 0.18 | 17.7, 18.7, 0.30, 0.17 |
| Held out, 30 days (16 cells) | 22.6, 23.9, 0.59, 0.19 | 21.9, 22.9, 0.59, 0.20 |
| Held out, 60 days (41 cells) | 24.9, 26.9, 0.08, −0.02 | 24.2, 26.1, 0.08, −0.02 |

Nothing passes (a pass needs an error beyond noise of 7 points or less, a slope of 0.5 or more, and the favourite right in 70% of the clear cells). Calling every cell even still has a smaller gap than the simulator (10.4 points on the 30-day cells, 7.7 on the 60-day cells), so simulated matchup rates stay out of deck choice.

The held-out gap is 0.7 points smaller on both windows. Two of the six held-out decks are control decks by the role (Azorius Control and Izzet Mission), so these cells are where the role reaches a control deck other than 4c Control. A move of 0.7 points at 100 games a pairing, with the land-order fix in it as well, is no sign that it helped them.

The development gap is 0.8 to 1.0 points larger, and that is noise in 4c Control's ten pairings at 100 games each. The same run without the role scores 17.0 and 16.9 (`dev-game1-off.json`), so the land-order fix did not move it, and only those ten pairings differ between the two. With the ten taken from the runs of 1,200 games instead, the gap is 16.2 points without the role and 16.4 with it on the 30-day cells, and 17.1 and 17.2 on the 60-day cells.

15 of the 17 identical-list controls pass. Dimir Control's failed (seat 0 won 44.2% of 400) and so did Mono-Green Landfall's (55.0% of 400). Both pass when played again on other seeds with three times the games (50.8% and 49.8% of 1,200, `--seed 5001`, `controls-rerun.json`). Dimir Control's failed the same way on these seeds in the first round (44.0%) and passed its rerun then too, so both read as chance: with 17 controls at 95%, two or more fail about one time in five.

## What this leaves

- The gap is where it was. 4c Control wins 39% of its game ones against the creature decks here, and 22% against Mono-Green Landfall, where public matches have it at 42 to 46%; public matches have the spell decks as a group at 48 to 54% against the creature decks. None of the review's quick fixes moves the default pilot.
- What the lookahead cannot see is unchanged: a one-turn horizon gives no credit to a sweeper kept for a bigger board, and "wait" rules can only break ties. The review's larger items address this (a lookahead that holds sorceries and abilities, an evaluation that credits answers in hand) and none of them is a quick fix.
- Its two medium items were not part of this choice: castability by colour, and the sideboard plan's three flaws with best-of-three scoring.

## Commands

`D` is `../harness/decks/meta-2026-12-14`, `DEV` the 11 development lists, `R` this file's folder.

```
hillsim cards $D/*.txt | head -17                      # each list's role
hillsim positions positions/control-role.pos --check --seeds 300 [--foe greedy]
for p in skilled skilled-fast; do hillsim positions positions --pilot $p --seeds 100 --out $R/positions-$p.json; done
for p in skilled skilled-fast; do hillsim positions positions --pilot $p-noR --foe skilled-noR --seeds 100 --out $R/positions-$p-noR.json; done

run() { hillsim run "$@" --unit game1 --board none --controls 0 --trust ../harness/card-trust/standard.tsv; }
run $DEV --pairs 1000 --seed 1001 --replay-pairs 0 --pilot skilled-fast-noR --out $R/dev-fast-off.json
run $DEV --pairs 1000 --seed 1001 --replay-pairs 0 --pilot skilled-fast --out $R/dev-fast.json
run $DEV --pairs 50 --seed 1001 --pilot skilled-noR --out $R/dev-game1-off.json
run $DEV --pairs 50 --seed 1001 --pilot skilled --out $R/dev-game1.json
for p in skilled-noR skilled; do for x in $OTHERS; do    # the ten other development decks
  run $D/4c-control.txt $D/$x.txt --pairs 600 --seed 2001 --replay-pairs 0 --pilot $p --out $R/control.$p.$x.json
done; done
python3 analysis/sides.py $R/dev-fast-off.json $R/dev-fast.json
python3 analysis/sides.py $R/dev-game1-off.json $R/dev-game1.json

hillsim usage $D/4c-control.txt $D/mono-green-landfall.txt --games 100 --overrules

# all 17 decks, and the summary lines only
hillsim run $D/*.txt --unit game1 --pairs 50 --seed 1001 --board none --controls 400 --trust ../harness/card-trust/standard.tsv --out $R/game1.json
for w in 30 60; do for s in all dev held; do python3 analysis/calibrate.py data/mtgdecks-standard-${w}d-2026-12-14.txt $R/game1.json --set $s | head -9; done; done
for w in 30 60; do python3 analysis/calibrate.py data/mtgdecks-standard-${w}d-2026-12-14.txt $R/dev-game1-off.json --set dev | head -3; done

# the two identical-list controls that failed, on other seeds
hillsim run $D/dimir-control.txt $D/mono-green-landfall.txt --unit game1 --pairs 1 --seed 5001 --board none --controls 1200 --replay-pairs 0 --trust ../harness/card-trust/standard.tsv --out $R/controls-rerun.json
```

The reports beside this file were made by the build of the sources this pull request ends on. The trial numbers (single rules, the rules made to hold for the lookahead) are from trial builds and have no report here; the trial letters are not in the code. `--set held` without `head -9` prints rows for the held-out decks; anyone who tunes a pilot after reading them has to say so.
