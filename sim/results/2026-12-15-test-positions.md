# Test positions for the pilot (2026-12-15)

Exploratory. This says which plays the pilot gets wrong on set boards; it is not a measure of how well it wins.

Since this was written the default pilot has changed (a play followed by holding the rest of the mana, and card choices by a fitted model): it passes 89% of seeds, 53 positions on every seed and 6 on none. Those results are in `2026-12-15-fitted-evaluation.md`. The pilot measured below is `skilled-noCT` today. One position has changed since: "Stock Up takes the sweeper" no longer has a Great Hall of the Biblioplex on the battlefield (that pilot still passes it on no seed).

## What was run

63 positions in `positions/`, each a board with the play a strong player makes and the plays to avoid (format and commands in `positions/README.md`). Sources: Reid Duke's "Level One" course and "How to Think Probabilistically in MTG", Mike Flores's "Who's the Beatdown?", the code claims of the outside review of PR 69, and turns of 4c Control against Mono-Green Landfall with the real lists. Each position is played on 100 seeds, the other seat by the skilled pilot unless the position scripts it. The seed picks the order of each hand, the deals the lookahead tries and the order of a library dealt from a list.

A reference player that makes the wanted plays passes all 63 on 300 seeds, and on 100 seeds against each of three other pilots in the other seat, so every position can be passed.

```
hillsim positions positions --seeds 100 --pilot PILOT --out results/2026-12-15-test-positions/PILOT.json
```

## Result

Share of seeds passed, by principle:

| Principle | Positions | greedy | pilot | skilled-fast | skilled | skilled-deep |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| threats and answers | 6 | 17% | 17% | 67% | 96% | 87% |
| card advantage | 6 | 67% | 67% | 67% | 72% | 80% |
| card selection | 8 | 12% | 12% | 62% | 62% | 62% |
| mana and tempo | 8 | 35% | 35% | 62% | 82% | 87% |
| combat | 6 | 67% | 67% | 83% | 83% | 83% |
| instant speed | 2 | 0% | 0% | 0% | 50% | 42% |
| mulligans | 6 | 33% | 67% | 83% | 83% | 83% |
| thinking in probabilities | 2 | 50% | 50% | 50% | 50% | 50% |
| role and racing | 6 | 59% | 59% | 83% | 100% | 83% |
| life as a resource | 4 | 75% | 75% | 100% | 100% | 100% |
| sequencing | 8 | 62% | 62% | 100% | 100% | 100% |
| information | 1 | 0% | 0% | 0% | 0% | 0% |
| all | 63 | 43% | 47% | 73% | 82% | 81% |
| passed on every seed | 63 | 26 | 28 | 46 | 49 | 42 |
| passed on no seed | 63 | 34 | 32 | 17 | 9 | 10 |

`pilot` is the first pilot, `skilled-fast` the skilled pilot's rules without its lookahead, `skilled` the default, `skilled-deep` the longer lookahead. The order is the order the calibration runs found, which is some evidence that the positions measure something real. With two to eight positions a principle, one position moves a row by 12 to 50 points.

The skilled pilot gets the basics right: racing, lethal counts, blocks, life as a resource, the order of plays within a turn, when to sweep, which creature to kill. What the lookahead adds over the rules is everything that waits for the other player's turn: holding a counterspell, drawing at their end step, removal in response.

## What the skilled pilot breaks

Fourteen positions: nine on every seed, five on some.

| Position | Seeds passed | What it did | Cause in the code |
| --- | ---: | --- | --- |
| a two-drop now and the counterspell still up | 3 | Held all four lands; never cast the Storm Crow | The lookahead values "cast this" with no mana held afterwards, so a play followed by holding the rest is never compared as one plan (`search.rs`). |
| Stock Up now, No More Lies still up | 69 | On the other seeds held all five lands | Same. It passes more often here because nothing else in the hand could use the two lands left. |
| draw at their end step, not in the main phase | 84 | On the other seeds never cast Inspiration | It held the mana, and at their end step the lookahead rated passing above drawing two cards with mana that was otherwise lost (seed 10: -4.25 against -4.78). The rules cast it. |
| Stock Up takes the sweeper when the board is lost without it | 0 | Took Jeskai Revelation and Together as One at 8 life against eight power, and died | Cards are chosen by mana value and lands wanted, not by the board (`policy.rs`, `want`). |
| Duress takes the sweeper when the board is winning | 0 | Took Opportunity, the most expensive card, and left Day of Judgment | Same rule, through `take`. |
| scry away the card that does nothing on this board | 0 | Kept Shock on top against two 6/6s | A spell stays on top if the lands will pay for it within two more (`policy.rs`, `wanted`). |
| the counterspell for the big spell, not the mana creature | 77 | Countered Llanowar Elves on the other seeds | The rule counters any creature and any spell of two mana or more (`policy.rs`, `cast_score`). The lookahead overrules it only when its four deals of their hand show the bigger spell. |
| no more creatures into a sweeper when three already win | 0 | Cast both Grizzly Bears | Nothing in the evaluation says that cards on the table past what wins are exposed. |
| two small attackers together at the planeswalker | 0 | Both Bears at the player; Teferi lived | An attacker goes at a planeswalker only if it kills it alone (`policy.rs`, `ChooseAttackTarget`). |
| attack the planeswalker into the card that would wreck you | 0 | Both creatures at the player, into Settle the Wreckage | Same. |
| the flash creature comes in as a blocker | 0 | Cast Ambush Viper in their beginning of combat, before attackers | The rules cast a flash creature at their end step, or before attackers if it taps something. A flash blocker is found only by the lookahead, which casts it at the first step where it helps: one step too early. |
| card draw on the quiet turn (judgement) | 33 | Held Murder mana with nothing to kill | Holding is compared with casting over one turn only. |
| two lands under a hand of expensive spells go back (judgement) | 0 | Kept | A two-land hand with no cheap spell goes back only in a deck with 41% lands or more (`policy.rs`, `keeps`). |
| the creature after combat when it changes nothing in combat (judgement) | 0 | Cast it first | Nothing models what the other player knows. Against a bot it changes no result. |

Which side each hurts matters for the calibration gap (spell decks win too little against creature decks). Splitting mana, card choice by the board, the counterspell's target and flash timing are mistakes of the spell decks. Overextending into a sweeper and leaving a planeswalker alone are mistakes of the creature decks, so fixing only those would widen the gap.

## Limits

- The "right play" in each position is one reading of the source. Three positions are marked `judgement`; any of the others may be wrong too, and the team should correct or delete what they disagree with.
- 63 positions are a small sample and most use plain cards on small boards. A pass says the pilot makes that play there, not that it makes it in a real game.
- The other seat is scripted or a bot, so plays that are right because of what a person would do next are tested only by their timing.
- `greedy` and `pilot` take the first option they are shown in many decisions. The order of a hand is shuffled by the seed, but the order of a library's top cards is the position's, so their numbers on the three Stock Up positions depend on where the wanted card sits.
- Positions with real lists use development decks only.

## Review

An independent review of the first version found twelve things, all fixed before the numbers above: one position the right play failed on 5% of seeds (a second Hydra drawn from a shuffled library), two that passed for a cast in the other player's upkeep, a Duress position that passed on mana value alone, results that depended on the order cards were listed in, `open N` read after the untap step, card names in `avoid`, `count` and `foe` lines that were never checked, five seeds reported as if exact, and three `why` lines with wrong numbers.

## Next

The fitted evaluation gets inputs for what the failures have in common: mana spent against mana available, the clock each way, answers in hand against the threats on the table, and what stays in hand against a sweeper. These positions are its first check, before any run of games.
