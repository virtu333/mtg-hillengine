# Test positions for the pilot (2026-12-15)

Exploratory. This says which plays the pilot gets wrong on set boards; it is not a measure of how well it wins.

## What was run

63 positions in `positions/`, each a board with the play a strong player makes and the plays to avoid (format and commands in `positions/README.md`). Sources: Reid Duke's "Level One" course and "How to Think Probabilistically in MTG", Mike Flores's "Who's the Beatdown?", the code claims of the outside review of PR 69, and turns of 4c Control against Mono-Green Landfall with the real lists. Each position is played on 5 seeds, the other seat by the skilled pilot unless the position scripts it. A reference player that makes the wanted plays passes all 63, so every position can be passed.

```
hillsim positions positions --seeds 5 --pilot PILOT --out results/2026-12-15-test-positions/PILOT.json
```

## Result

Share of seeds passed, by principle:

| Principle | Positions | greedy | pilot | skilled-fast | skilled | skilled-deep |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| threats and answers | 6 | 17% | 17% | 67% | 93% | 80% |
| card advantage | 6 | 67% | 67% | 67% | 73% | 80% |
| card selection | 8 | 38% | 38% | 75% | 75% | 75% |
| mana and tempo | 8 | 38% | 38% | 62% | 88% | 88% |
| combat | 6 | 67% | 67% | 83% | 83% | 83% |
| instant speed | 2 | 0% | 0% | 0% | 50% | 50% |
| mulligans | 6 | 33% | 67% | 83% | 83% | 83% |
| thinking in probabilities | 2 | 50% | 50% | 50% | 50% | 50% |
| role and racing | 6 | 67% | 67% | 83% | 100% | 83% |
| life as a resource | 4 | 75% | 75% | 100% | 100% | 100% |
| sequencing | 8 | 62% | 62% | 100% | 100% | 100% |
| information | 1 | 0% | 0% | 0% | 0% | 0% |
| all | 63 | 48% | 51% | 75% | 84% | 82% |
| passed on every seed | 63 | 30 | 32 | 47 | 52 | 49 |

`pilot` is the first pilot, `skilled-fast` the skilled pilot's rules without its lookahead, `skilled` the default, `skilled-deep` the longer lookahead. The order is the order the calibration runs found, which is some evidence that the positions measure something real.

The skilled pilot gets the basics right: racing, lethal counts, blocks, life as a resource, the order of plays within a turn, when to sweep, which creature to kill. What the lookahead adds over the rules is everything that waits for the other player's turn: holding a counterspell, drawing at their end step, removal in response.

## What the skilled pilot breaks

Eleven positions, nine on every seed.

| Position | What it did | Cause in the code |
| --- | --- | --- |
| a two-drop now and the counterspell still up | Held all four lands; never cast the Storm Crow | The lookahead values "cast this" with no mana held afterwards, so a play followed by holding the rest is never compared as one plan (`search.rs`). "Stock Up now, No More Lies still up" passes only because nothing else could use the two lands left. |
| Stock Up takes the sweeper when the board is lost without it | Took Jeskai Revelation and Together as One at 8 life against eight power, and died | Card choice goes by mana value and lands wanted, not by the board (`policy.rs`, `want`). |
| scry away the card that does nothing on this board | Kept Shock on top against two 6/6s | Same. |
| the counterspell for the big spell, not the mana creature (3 of 5) | Countered Llanowar Elves on two seeds | The rule counters any creature and any spell of two mana or more (`policy.rs`, `cast_score`). The lookahead overrules it only when its four deals of their hand show the bigger spell. |
| no more creatures into a sweeper when three already win | Cast both Grizzly Bears | Nothing in the evaluation says that cards on the table past what wins are exposed. |
| two small attackers together at the planeswalker | Both Bears at the player; Teferi lived | An attacker goes at a planeswalker only if it kills it alone. |
| attack the planeswalker into the card that would wreck you | Both creatures at the player, into Settle the Wreckage | Same. |
| the flash creature comes in as a blocker | Cast Ambush Viper in their beginning of combat, before attackers | The rules cast a flash creature at their end step, or before attackers if it taps something. A flash blocker is found only by the lookahead, which casts it at the first step where it helps: one step too early. |
| card draw on the quiet turn (judgement, 2 of 5) | Held Murder mana with nothing to kill | Holding is compared with casting over one turn only. |
| two lands under a hand of expensive spells go back (judgement) | Kept | A two-land hand with no cheap spell goes back only in a deck with 41% lands or more (`policy.rs`, `keeps`). |
| the creature after combat when it changes nothing in combat (judgement) | Cast it first | Nothing models what the other player knows. Against a bot it changes no result. |

Which side each hurts matters for the calibration gap (spell decks win too little against creature decks). Splitting mana, card choice by the board, the counterspell's target and flash timing are mistakes of the spell decks. Overextending into a sweeper and leaving a planeswalker alone are mistakes of the creature decks, so fixing only those would widen the gap.

## Limits

- The "right play" in each position is one reading of the source. Three positions are marked `judgement`; any of the others may be wrong too, and the team should correct or delete what they disagree with.
- 63 positions are a small sample and most use plain cards on small boards. A pass says the pilot makes that play there, not that it makes it in a real game.
- The other seat is scripted or a bot, so plays that are right because of what a person would do next are tested only by their timing.
- Positions with real lists use development decks only.

## Next

The fitted evaluation gets inputs for what the failures have in common: mana spent against mana available, the clock each way, answers in hand against the threats on the table, and what stays in hand against a sweeper. These positions are its first check, before any run of games.
