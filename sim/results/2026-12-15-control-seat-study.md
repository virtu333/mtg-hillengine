# Second outside play study: 4c Control's seat against Mono-Green Landfall (2026-12-15)

Exploratory. This is a review of a second study made outside the project: what of it reproduces on our engine, what its test positions show, and what was taken from it. The first study is in `2026-12-15-outside-play-study.md`. Both studies found the pilot playing its land before a play that should come first, and the fix for that is described at the end; it changes the default pilot's games.

## Summary

- Unlike the first study, this one ran on our engine with the default pilot (main at `1cda67b0`), and it looked only at what Control could see. Everything rerun here matches it: the same 400 game ones, the same 200 best-of-three matches, the same results on its positions.
- Its main finding is real. With a land play on offer, Control plays the land and then casts Stock Up or Tablet of Discovery, although the lands already in play paid for the spell. By the study's strict count that is 100 of 400 game ones. Stock Up then shows its five cards with the land drop already spent, and Tablet mills a land that can no longer be played (19 of its 51 games).
- The cause is the one the first study found for Mono-Green's warp and crew: with a land play on offer the lookahead only compares lands, and the rule policy plays the land first.
- Taken from it: its eight positions and its ninth (a diagnostic the checker could not score), in `positions/4c-control-seat.pos`, and one addition to the position checker so the ninth can be scored. The default pilot of that day failed all nine on every seed.
- Dave chose to fix the order as well (2026-12-15). The default pilot now casts a spell that may find a land before the land, when it would cast it next anyway and the lands in play pay for it the same way, and it weighs a warp or a crew that the land's trigger should see against playing the land first. Of the four positions about order (two from this study, two from the first), it passes three on every seed and Stock Up before the land on 83 of 100; on the other 17 it does not cast Stock Up that turn.
- In the study's 400 games Control now casts Stock Up before its land on 123 turns (30 before) and Tablet on 90 (19), and Mono-Green crews before its land on 52 (7).
- The fix is correct play and not a calibration fix. On the 11 development decks the spell decks win 38.5% of games against the creature decks with it and 38.4% without it (+0.2 points, range −0.8 to +1.1). Public matches have them at 48 to 54%.

## What the study was

An outside agent built the repository at `1cda67b0`, ran `hillsim` unchanged on the two 2026-12-14 lists, and wrote a separate observer program that replays the same games and logs only Control's decisions, with Control's hand, the cards its spells showed it and the public zones. By its account it did not read Mono-Green's hand or library, and it reviewed 72,445 Control decisions in 400 game ones. It counted nine kinds of flagged choice, reduced one example of each to a test position, and ran 100 pairs of best-of-three matches for context.

## What reproduces

| Its claim | Here |
| --- | --- |
| Control won 85 of 400 game ones (seed 1, 200 pairs, no sideboards) | Same study digest (`46aa2b8e`), so the same games: 85 of 400, 21% |
| Control won 32 of 200 matches, 39 of 200 game ones, 94 of 293 post-board games (100 pairs, default plan) | Same digest (`54b638e8`), same counts |
| Its deck files are the registered lists | Byte for byte |
| Its eight positions pass with the reference player and fail on every seed with the default pilot | Reference player 300 of 300 on each against both other-seat pilots; default pilot 0 of 3,000 on each |
| Its two cited games (seed 160535307878501 in seat 1, turn 7; seed 160535307878466 in seat 0, turn 7) | Both are in `hillsim trace` of those seeds as described |
| 55 flagged land-then-Stock-Up turns and 51 land-then-Tablet turns | All 106 are a land followed at once by that spell in our traces of the same 400 games |
| The shock-land diagnostic can't be scored | True at the time: the reference player had no way to decline a land's optional payment. Fixed here (below) |
| The trust file does not cover Sundown Pass, Bushwhack, Llanowar Elves and Lumbering Worldwagon | Three have no row. Llanowar Elves has one, as "tested" (a supporting card in passing scenarios), not "verified" |

Its count of the main finding is a strict one: the spell had to be castable before the land with the same taps, no life paid and no creature of Control's in play. A rough count from the text of our traces, which only asks that the lands in play at the start of the turn could pay, finds 116 such Stock Up turns in 103 games and 97 Tablet turns in 87 games. "A land, then at once that spell" of any kind is 164 games for Stock Up and 225 for Tablet, most of which needed the land.

## Why the pilot does this

With a land play on offer in a main phase, the lookahead's `priority` (`search.rs`) hands the decision to `land`, which compares the lands and nothing else. The rule policy scores a land play above every spell, with one exception for a landfall permanent that a plain cast can put down first (`policy.rs`, `priority`). So "this spell, then the land" is never weighed against "the land, then this spell" by either part. The first study's two failing positions (a warp before Fabled Passage, a crew before the land) are the same gap from Mono-Green's side.

The shock-land payment is separate. `you_may` in `policy.rs` pays for an untapped land when `wants_mana_now` finds a use for the mana this turn, and that goes by cost alone: Flashback with an empty graveyard counts as a one-mana spell to cast.

## The positions on our engine

`positions/4c-control-seat.pos` holds the nine, with the real lists as each library (`rest`). Seeds passed of 100, by the pilots of before the fix (`skilled-noO` is that default pilot today):

| Position | Principle | Games of 400 (study's count) | skilled-fast | skilled-noO |
| --- | --- | ---: | ---: | ---: |
| Stock Up before the land it might replace | sequencing | 53 | 0 | 0 |
| Tablet of Discovery before the land, for the land it mills | sequencing | 51 | 0 | 0 |
| No life for an untapped land with nothing to cast | life as a resource | 11 | 0 | 0 |
| Cori Mountain Monastery with mana that would go unused | mana and tempo | 3 | 0 | 0 |
| Day of Judgment kept from a lone earthbent land (judgement) | card advantage | 2 | 100 | 0 |
| Spell Snare on the Cultivator, Defeat kept, Consult at their end step (judgement) | threats and answers | 1 | 100 | 0 |
| Spell Snare while it has a target, Sear kept (judgement) | threats and answers | 1 | 100 | 0 |
| Stock Up takes the Sear that Tablet's mana still casts (judgement) | card selection | 5 | 0 | 0 |
| Stock Up digs again when neither Defeat can be cast (judgement) | card selection | 1 | 0 | 0 |

`skilled-noC`, where the rules choose cards, fails all nine as well.

What that default pilot does:

- **Stock Up.** It plays the second Sacred Foundry for 2 life, then casts Stock Up with the three lands it had and takes Inevitable Defeat and No More Lies. An Island was among the five.
- **Tablet.** It plays Cori Mountain Monastery, casts Tablet and mills Sundown Pass, which it can no longer play.
- **Shock land.** On turn one with Flashback as its only one-mana spell and an empty graveyard, it pays 2 life for an untapped Foundry.
- **Monastery.** In Mono-Green's end step with five lands untapped and nothing to answer, it does nothing.
- **Day of Judgment.** It sweeps a single 2/2 earthbent land, which comes back as a land.
- **Spell Snare, twice.** It lets the Cultivator resolve and removes it later the same turn with Inevitable Defeat or Sear.
- **Stock Up's picks.** It takes a second Tablet and a second No More Lies over Sear, and two Inevitable Defeats with no black source.

Three of the five positions marked `judgement` are passed by the rule policy alone and failed by the default pilot, before the fix and after it: there the lookahead overrules a rule that had it right. The positions do not say why. `hillsim positions positions/4c-control-seat.pos --only "Spell Snare while" --explain --threads 1 --seeds 1` prints what the lookahead compared.

With the new file the whole set is 80 positions, and the default pilot of before the fix passes 76% of seeds: 58 positions on every seed, 4 on some, 18 on none (the 71 before: 86%, 58, 4, 9).

## What was changed from the study's files

- **Stock Up before the land.** The study's position also asked for a specific pick (Island and Inevitable Defeat). That part is a judgement, and the order is not: seeing five cards before the land drop is spent is never worse when the same lands pay. The position here asks only for the order.
- **The shock-land diagnostic is now a scored position.** A position line can name the optional thing a card offers as it is played: `avoid accept "Sacred Foundry"` is broken by a pilot that pays the 2 life, and the reference player declines it. Before this the reference player had no instruction for that choice and followed the rule policy, which pays. A test covers both halves and fails with either removed.
- **Five positions carry `judgement`**, as in the study: the wanted play is a preference a strong player could argue with, and the count of games is small.
- Every `why` was rewritten in our format, and each `source` names the traced game.

## Smaller points

- The study's 21% for Control in game ones is lower than the 25 to 28% of earlier, smaller runs on other seeds. A run of 400 games has a range of about 4 points either way.
- Its best-of-three run is the first with the current default pilot: 16% of 200 matches, against 42% of 164 public matches (60 days) and 46% of 37 (30 days). The archived run of 60 with the earlier pilot had 7.
- It found no sideboard change to recommend, and no target-selection test that failed on every seed (364 casts of Inevitable Defeat and 235 of Sear reviewed).
- Its observer program is a useful shape for later work: the same engine and agents, logging one seat's decisions with only that seat's information. It was read, not added to the repository.

## The land-order fix

Both studies come down to one gap: with a land play on offer, the lookahead compared lands and nothing else, and the rule policy plays the land first. The fix is in the lookahead (`search.rs`); the rule policy, and so the players imagined inside a lookahead, are as they were.

**A play that may find a card comes before the land.** At the land drop, if a play on offer may hand the pilot a card to play this turn (a draw, a look at the top cards, a search to hand, a milled or exiled card that may be played: `profile.rs`, `finds_cards`), the pilot plays the land on a copy of the game and asks what it would do next there, with its usual lookahead. If the answer is that play, and what is in play pays for it the same way with the land as without, the play comes first. Otherwise the land is played and the answer is kept for the decision it was given for. So the rule changes the order and nothing else: whether to cast the spell at all is decided once, by the same lookahead as before. (A first build asked twice, once on the copy and once after the land, and cast Stock Up on 98% of seeds of the first position where the pilot before it cast it on 86%.)

The land stays first in four cases:

- The new land would help pay. With Steam Vents and two Mountains in play, an Island in hand pays Stock Up's blue and leaves the Vents open for either colour; before the Island, the Vents pay it. That is another line, not the same line in a better order.
- The new land could pay for "counter target spell unless its controller pays": the opponent has an untapped land that makes blue mana, and the new land would be one of two or more left open while the spell is on the stack.
- The land would show a hidden card as it enters (a surveil land). The copy holds the real library, so the pilot asks nothing there.
- The play counts lands (Consult the Star Charts looks at one card more with the land played; Mysteries of the Deep draws a third card after it).

**A warp or a crew that the land's trigger should see is weighed beside the lands.** A landfall permanent that only its warp cost puts down before the land, and a crew while a landfall permanent is in play, are tried like another land: on the same deals, with the land first in a tie. The policy already cast a landfall permanent in full before the land.

`skilled-noO` is the pilot without both. It plays the same games as the default pilot did before: all 55 pairings of the archived development run (`2026-12-15-fitted-evaluation/dev-game1.json`) and the study's 400 game ones have the same digests.

### On the positions

Seeds passed of 100:

| Position | Before (`skilled-noO`) | After (`skilled`) |
| --- | ---: | ---: |
| Stock Up before the land it might replace | 0 | 83 |
| Tablet of Discovery before the land, for the land it mills | 0 | 100 |
| Warp before the first Passage trigger (first study) | 0 | 100 |
| Crew before the land that doubles Worldwagon (first study) | 0 | 100 |

On the other 17 seeds of the Stock Up position the pilot keeps its mana open and does not cast Stock Up that turn. That is its lookahead's call on that board and the fix leaves it alone: it casts Stock Up there on 86% of 300 seeds with the fix and without. The other 76 positions give the same counts as before, position by position. The whole set is now at 81% of seeds: 61 positions on every seed, 5 on some, 14 on none.

### In games

The study's 400 game ones of 4c Control against Mono-Green Landfall, traced again with the fix (counts from the text of the traces, turns where both happened):

| | Before | After |
| --- | ---: | ---: |
| Stock Up cast, then a land played | 30 turns | 123 |
| A land played, then Stock Up cast | 250 | 155 |
| Tablet of Discovery cast, then a land played | 19 | 90 |
| A land played, then Tablet cast | 325 | 246 |
| Worldwagon crewed, then a land played | 7 | 52 |
| A land played, then Worldwagon crewed | 95 | 47 |
| Harmonizer warped, then a land played | 3 | 5 |
| A land played, then Harmonizer warped | 18 | 18 |

By the rough count used above (a land followed at once by the spell, on a turn where the lands in play at its start could pay), land-then-Stock-Up falls from 116 turns to 35 and land-then-Tablet from 97 to 25. What remains is mostly the first of the four cases: on a first build, which printed its reasons over these games, the land stayed first because it changed how the spell was paid for 39 Stock Ups and 30 Tablets.

That first build held the land first whenever the opponent had any land untapped. Against Mono-Green, which has no counterspell, that check alone kept the land in front of 32 Stock Ups and 27 Tablets, so it now asks for an untapped land that makes blue mana. Other spells of the same kind come first too: Bushwhack, Together as One and Jeskai Revelation in these games.

The warp comes before the land on 5 turns and after it on 18, much as before. On five of the 18 Mono-Green began the turn with two lands, so the land paid for the warp; on the others the lookahead scored the land first as no worse. They were not looked at turn by turn.

4c Control won 85 of the 400 games before and after. 75 of the 85 are the same games; the winner changed in 20 games, ten each way, and 193 games are played the same from the first decision to the last.

### On the development decks

Four runs of the 11 development decks on the same seeds (`--pairs 50 --seed 1001`, 55 pairings, 5,500 games each, none unresolved, every replay check repeated). The spell decks' share of the 3,000 games against the creature decks, and the change from the first row pairing by pairing:

| Run | Spell side | Change (range over the 30 pairings) | Pairings with other games |
| --- | ---: | --- | ---: |
| No deck with the fix (`skilled-noO`, `dev-game1-off.json`) | 38.4% | | |
| Every deck with it (`skilled`, `dev-game1.json`) | 38.5% | +0.2 (−0.8 to +1.1) | 55 of 55 |
| The six spell decks only (`dev-game1-spell.json`) | 38.5% | +0.2 (−0.5 to +0.8) | 45 |
| The five creature decks only (`dev-game1-creature.json`) | 38.3% | −0.1 (−0.8 to +0.6) | 31 |

No change that can be told from noise, for either side or for both. By deck the largest moves are Azorius Momo +1.2 and Dimir Midrange −1.0 against the creature decks with only the spell decks on it (4c Control +0.6), and Lifegain +1.7 and Mono-Green Landfall −1.2 against the spell decks with only the creature decks on it. Each of those is a share of 500 or 600 games, where two unrelated runs would differ by about 3 points.

Run time was the same on the two builds before this one: on the first a run without the fix took 1,516 core-seconds and one with every deck on it 1,520, and on the second the two runs with one side on the fix took 1,548 and 1,537. The four runs of this table shared the machine with other jobs and can't be timed; what changed after the second build (below) adds no lookahead.

The two earlier builds, measured the same way: the first, with the wider check for open mana, +0.2 (−0.7 to +1.1) with every deck on it, +0.3 with the spell decks only, −0.1 with the creature decks only; the second +0.0 (−1.0 to +1.0), +0.1 and −0.1.

The earlier version in `README.md` ("tried and left off") lost the spell decks 1.5 points with every deck on it. It weighed "the spell first" against "the land first" as options of one lookahead, so it could also change whether the spell was cast; this one cannot.

### What an independent review changed

The pull request was read by a reviewer who was given the code and not this write-up. Four findings changed the pilot, each with a test that fails without its fix; the numbers above are from the build with all four.

- **"This play, then keep the mana open" lost its second half.** When the lookahead's answer on the copy was Stock Up and then holding the rest of the mana, the pilot cast Stock Up before the land and then forgot the hold. The hold now comes with the play.
- **A spell that counts a land this turn.** The check for "the play counts lands" read only "lands you control", so Mysteries of the Deep (a third card if a land entered this turn) went before the land. A spell with any line about landfall or a land entering now stays behind the land. A draw that belongs to another player ("its controller draws a card") no longer counts as finding a card either. Over the whole card pool 14 cards change, all to "the land first".
- **The look budget.** The question on the copy could use up a game's last looks, and the stored answer was then dropped. It is now followed, and no new question is asked past the budget.
- **The pilot's own guards.** The answer came from a fresh copy of the rule policy, without what the pilot had ruled out this turn. The pilot now checks the play against its own rules before moving it.

The check for open blue mana reads only lands and is documented as rough.

## Not taken, and why

- **The shock-land rule.** A fix needs `wants_mana_now` to ask whether the one-mana spell has anything to do, not only what it costs. 11 of 400 games, 2 life each. With Stock Up or Tablet cast first the pilot pays that life a little less often, since the spell is no longer a reason to want the land untapped.
- **A spell first where the new land would pay in another way.** 39 Stock Ups and 30 Tablets in the 400 games, by the first build's count. It needs a comparison of the mana left open by the two lines, colour by colour, and is a judgement where the lands differ.
- **The three positions where the lookahead overrules the rules.** They need a look at what the lookahead compares before anything is changed, and each was seen once or twice in 400 games.
- **The rule policy.** `skilled-fast`, and the players inside a lookahead, still play the land first.

## Commands

```
hillsim positions positions/4c-control-seat.pos --check --seeds 300 [--foe greedy]
hillsim positions positions/4c-control-seat.pos --pilot skilled --seeds 100 --out results/2026-12-15-control-seat-study/positions-skilled.json
hillsim positions positions/4c-control-seat.pos --pilot skilled-noO --seeds 100 --out results/2026-12-15-control-seat-study/positions-skilled-noO.json
hillsim positions positions/4c-control-seat.pos --pilot skilled-fast --seeds 100 --out results/2026-12-15-control-seat-study/positions-skilled-fast.json
hillsim positions positions/4c-control-seat.pos --only "Stock Up before" --explain --threads 1 --seeds 1
hillsim run ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --unit game1 --pairs 200 --seed 1 --board none --controls 0
hillsim run ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --unit bo3 --pairs 100 --seed 1 --board default --controls 0
hillsim trace ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --seed 160535307878501 --second
```

The 400 game ones are seeds 160535307878401 to 160535307878600, two games a seed; `--second` prints the one where the decks swap seats (Control in seat 1). The two `run` lines give the study's digests with `--pilot skilled-noO`.

The development runs (`DEV` is the 11 development lists, `R` is `results/2026-12-15-control-seat-study`):

```
run() { hillsim run $DEV --unit game1 --pairs 50 --seed 1001 --board none --controls 0 --trust ../harness/card-trust/standard.tsv "$@"; }
run --pilot skilled-noO --out $R/dev-game1-off.json
run --pilot skilled --out $R/dev-game1.json
run --pilot skilled-noO --pilot-for 4c-control=skilled --pilot-for azorius-momo=skilled ... --out $R/dev-game1-spell.json     # the six spell decks
run --pilot skilled-noO --pilot-for boros-momo=skilled --pilot-for lifegain=skilled ... --out $R/dev-game1-creature.json     # the five creature decks
python3 analysis/sides.py $R/dev-game1-off.json $R/dev-game1.json $R/dev-game1-spell.json $R/dev-game1-creature.json
```
