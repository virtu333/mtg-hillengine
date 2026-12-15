# Second outside play study: 4c Control's seat against Mono-Green Landfall (2026-12-15)

Exploratory. This is a review of a second study made outside the project: what of it reproduces on our engine, what its test positions show, and what was taken from it. No pilot plays differently after it, and no simulated game changes. The first study is in `2026-12-15-outside-play-study.md`.

## Summary

- Unlike the first study, this one ran on our engine with the default pilot (main at `1cda67b0`), and it looked only at what Control could see. Everything rerun here matches it: the same 400 game ones, the same 200 best-of-three matches, the same results on its positions.
- Its main finding is real. With a land play on offer, Control plays the land and then casts Stock Up or Tablet of Discovery, although the lands already in play paid for the spell. By the study's strict count that is 100 of 400 game ones. Stock Up then shows its five cards with the land drop already spent, and Tablet mills a land that can no longer be played (19 of its 51 games).
- The cause is the one the first study found for Mono-Green's warp and crew: with a land play on offer the lookahead only compares lands, and the rule policy plays the land first.
- Taken from it: its eight positions and its ninth (a diagnostic the checker could not score), in `positions/4c-control-seat.pos`, and one addition to the position checker so the ninth can be scored. The default pilot fails all nine on every seed.
- Not taken here: any change to the pilot. An earlier lookahead version of "a card-drawing spell before the land" was worth 0.2 points (se 0.4), so this is a question of correct play and will not close the gap with public results.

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

`positions/4c-control-seat.pos` holds the nine, with the real lists as each library (`rest`). Seeds passed of 100:

| Position | Principle | Games of 400 (study's count) | skilled-fast | skilled |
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

What the default pilot does:

- **Stock Up.** It plays the second Sacred Foundry for 2 life, then casts Stock Up with the three lands it had and takes Inevitable Defeat and No More Lies. An Island was among the five.
- **Tablet.** It plays Cori Mountain Monastery, casts Tablet and mills Sundown Pass, which it can no longer play.
- **Shock land.** On turn one with Flashback as its only one-mana spell and an empty graveyard, it pays 2 life for an untapped Foundry.
- **Monastery.** In Mono-Green's end step with five lands untapped and nothing to answer, it does nothing.
- **Day of Judgment.** It sweeps a single 2/2 earthbent land, which comes back as a land.
- **Spell Snare, twice.** It lets the Cultivator resolve and removes it later the same turn with Inevitable Defeat or Sear.
- **Stock Up's picks.** It takes a second Tablet and a second No More Lies over Sear, and two Inevitable Defeats with no black source.

Three of the five positions marked `judgement` are passed by the rule policy alone and failed by the default pilot: there the lookahead overrules a rule that had it right. The positions do not say why. `hillsim positions positions/4c-control-seat.pos --only "Spell Snare while" --explain --threads 1 --seeds 1` prints what the lookahead compared.

With the new file the whole set is 80 positions, and the default pilot passes 76% of seeds: 58 positions on every seed, 4 on some, 18 on none (the 71 before: 86%, 58, 4, 9).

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

## Not taken, and why

- **A card-selection spell or Tablet before the land (Control), and a warp or a crew before the land (Mono-Green).** One fix covers both studies: when such a play is on offer and the lands in play pay for it, let the lookahead compare "this first" with "the land first", or add the cases to the policy's rule. It is correct play. `README.md` ("tried and left off") has an earlier lookahead version limited to card-drawing spells: +0.2 points (se 0.4) for the deck that had it, and with every deck on it the spell decks lost 1.5 points (0.7), so the expected effect on calibration is small in either direction. Whether to build it is with Dave; the nine positions here and the two from the first study are its failing tests.
- **The shock-land rule.** A fix needs `wants_mana_now` to ask whether the one-mana spell has anything to do, not only what it costs. 11 of 400 games, 2 life each.
- **The three positions where the lookahead overrules the rules.** They need a look at what the lookahead compares before anything is changed, and each was seen once or twice in 400 games.

## Commands

```
hillsim positions positions/4c-control-seat.pos --check --seeds 300 [--foe greedy]
hillsim positions positions/4c-control-seat.pos --pilot skilled --seeds 100 --out results/2026-12-15-control-seat-study/positions-skilled.json
hillsim positions positions/4c-control-seat.pos --pilot skilled-fast --seeds 100 --out results/2026-12-15-control-seat-study/positions-skilled-fast.json
hillsim run ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --unit game1 --pairs 200 --seed 1 --board none --controls 0
hillsim run ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --unit bo3 --pairs 100 --seed 1 --board default --controls 0
hillsim trace ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --seed 160535307878501 --second
```

The 400 game ones are seeds 160535307878401 to 160535307878600, two games a seed; `--second` prints the one where the decks swap seats (Control in seat 1).
