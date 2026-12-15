# Outside play study of 4c Control against Mono-Green Landfall (2026-12-15)

Exploratory. This is a review of a study made outside the project: which of its claims hold in hillsim, what its proposed test positions show, and what was taken from it. No pilot plays differently after it, and no simulated game changes.

## Summary

- The study reads our code correctly on all four of its claims. Two of them are real misses of the default pilot, shown on test positions: it plays a land before a warp or a crew that should come first, and its Stock Up pick does not look at colours.
- Its games tell us nothing about our pilot. Both seats were played by hand in a Python ledger with both hands visible and its own shuffle. Its 6 to 2 for Green and its two "instructive mistakes" are that player's.
- Taken from it: its six positions and two more built from its first mistake, in `positions/4c-green-boards.pos`, and a fix to the position checker. The default pilot passes five of the eight on every seed and fails three on every seed.
- Not taken: any change to the pilot. The fixes mostly help Mono-Green, and Control already wins too rarely here: about 25 to 28% of simulated game ones against 42% of 164 public matches (60 days) and 46% of 37 (30 days).

## What the study was

Three best-of-three matches of the 2026-12-14 lists with the default sideboard plan, played by an outside agent that had no Rust toolchain. It dealt hands with a Python shuffle, chose every play for both seats and checked card counts, payments and life totals in a ledger. It then read our pilot's code, wrote four findings, six test positions and a Rust test that plays three native matches. Nothing in it was run on our engine before this review.

## The four claims

| Claim | In the code | What it means for the default pilot |
| --- | --- | --- |
| A land is played before a warp or a crew that should come first | True. With a land play on offer in a main phase, the lookahead only compares lands (`search.rs`, `priority` and `land`). The rule that puts a landfall permanent before the land (`policy.rs`, `priority`) knows a plain cast, not a warp cast and not a crew. | A real miss. Both positions fail on every seed, and each is a kill it does not find. |
| The rule policy never uses a land's ability, a crew or Sapling Nursery's protection | True (`policy.rs`, `ability_score`: every land ability but a fetch is refused). | Not a miss of the default pilot: its lookahead tries these plays. It concerns `skilled-fast` and the turns played inside a lookahead, where both players follow the rules. That second effect is not measured. |
| The evaluation counts spells the lands can't pay for | True. `best_use` reads no colours, the strategic model's "mana usable next turn" input is that number, and the check for "counter unless they pay" counts untapped lands. | Shown on one built position (Stock Up). The tax count has its own position (No More Lies), which the default pilot passes and `skilled-fast` fails. In 120 traced games no held Day of Judgment was short of a second white source by the names of Control's lands, a count that cannot see a card choice made without colours. |
| A game of a best-of-three can't be replayed with `trace` | True. A match gives each pilot a seed from the match seed, the game number and the seat; `trace` uses the seeds of a game-one study. | By design: `trace` prints game ones. The match layer already records a best-of-three game with checkpoints and replays it (the study's native test does this, below). What is missing is an option to write the records and a trace that reads one. |

## The positions on our engine

All six load. A reference player that makes the wanted plays passes five of them on 300 seeds, against two pilots in the other seat. The sixth ("An untapped Great Hall buys a turn") failed for a reason in our checker: `want activate "Great Hall of the Biblioplex"` was met by tapping the Hall for mana (its any-colour ability is the first one offered as a play), which left it unable to block. An `activate` line now never means a mana ability, in the reference player and in what counts as the pilot's act. The 63 earlier positions give the default pilot the same counts as before, position by position.

Two positions were added from the study's first "instructive mistake" (tapping out on its own turn and dying with a Great Hall in play), since the study's own position starts on the opponent's turn with every land untapped.

Seeds passed of 100:

| Position | Principle | skilled-fast | skilled |
| --- | --- | ---: | ---: |
| Warp before the first Passage trigger | sequencing | 0 | 0 |
| Crew before the land that doubles Worldwagon | sequencing | 0 | 0 |
| An untapped Great Hall buys a turn | combat | 0 | 100 |
| The Hall's mana instead of Stock Up (added) | combat | 0 | 100 |
| Stock Up and the Hall's mana too (added) | combat | 0 | 100 |
| Deny Defeat the life swing | instant speed | 0 | 100 |
| Stock Up takes the white source the sweeper needs | card selection | 0 | 0 |
| Three untapped lands that can't pay No More Lies | threats and answers | 0 | 100 |

What the default pilot does in the three it fails:

- **Warp before Passage.** It plays Fabled Passage by rule, with no lookahead, then casts Harmonizer in full and attacks for 2. Warp first is 8 and the game.
- **Crew before the land.** It casts Harmonizer first (the existing rule), then the Forest by rule, then crews and attacks for 16. Crew before the Forest is 30 and the game.
- **Stock Up.** It takes Day of Judgment and Jeskai Revelation, has one white source, and dies with the sweeper in hand. The pilot whose card choices follow the rules (`skilled-noC`) takes two lands. The lookahead rates casting Stock Up and passing the same, both as lost: the games it plays out from there do not find the line that lives either.

With the new file the whole set is 71 positions, and the default pilot passes 86% of seeds: 58 positions on every seed, 4 on some, 9 on none (63 positions: 89%, 53, 4, 6).

## How often this comes up in simulated games

120 game ones of the two lists were traced with the default pilot in both seats (seeds 1 to 120, Mono-Green named first). Mono-Green won 87. The counts below come from the text of the traces, read by a throwaway script; where they depend on the mana open at the start of a turn they are approximate.

- Mightform Harmonizer was cast on 69 turns, 5 of them by warp. The land came after it on 48 and there was no land on 11. On 10 the land came first, and on 9 of those three or more mana was open before the land.
- Lumbering Worldwagon was crewed on 47 of Mono-Green's own turns, after a land on 33. That order costs something with Harmonizer in play, which was so on 7, or with an Earthbender Ascension that has its four counters, which was not counted.
- 15 of the 120 games had at least one such turn. That counts turns where the order could have mattered, not wrong plays: a land before a Harmonizer cast in full is often right, since a warped one is exiled at the end of the turn.
- The default pilot does use the abilities the rule policy refuses: Great Hall became a creature 36 times, Worldwagon was crewed 57 times (on either player's turn), Sapling Nursery's ability was used 31 times and Ba Sing Se's 116.
- Control held Day of Judgment with at least three lands before its land drop and a board worth sweeping (two creatures or four power) on 71 turns, and cast it on 48. Of the other 23, three were short of a fourth land and none was short of a second white source, going by the names of its lands (which do not say whether one was tapped). Why the other 20 were not cast was not looked into, and the count only sees turns with Day already in hand.
- Control aimed Inevitable Defeat at Sapling Nursery 27 times. Eight times the Nursery exiled itself in response, so the 3 life each way did not happen. This is the study's second "instructive mistake", and our Control pilot makes it too. The Nursery leaves play either way; what Control loses is the 6-point swing in life and the choice of another target, which in the study's game was the Worldwagon that killed it. None of the eight positions asks this of Control: "Deny Defeat the life swing" tests Mono-Green's answer.

## The study's native test

Its Rust test plays three best-of-three matches with the default pilot and the default sideboard plan (match seeds 1, 2 and 3) and replays every game from its record. Appended to a copy of `matches.rs`, it compiled and passed. Mono-Green won all three matches 2 to 0, and all six game records replayed to the same checkpoints. The game seeds are the ones the study lists, so its reading of the seed function is right. Three matches say nothing about the matchup; the archived study of 60 (`2026-12-14-skilled-pilot/final-bo3.json`, an earlier pilot) has Control winning 7.

## Smaller points

- The study asks for a check of Lumbering Worldwagon's power under Harmonizer's doubling. The engine has it right: in the crew position the attack is lethal at exactly 30 life and not at 31.
- The card trust file has no row for Lumbering Worldwagon, as the study says. It has none for 39 cards of the 2026-12-14 lists and their sideboards, basic lands among them.
- The digest of a best-of-three study covers each game's result, turn count and decision count, not its plays. Two different games that agree on all three would look the same. Over the hundreds of games of a study this has not been a practical risk.

## Not taken, and why

- **A warp or a crew before the land.** It is the correct play and it is cheap to add, either as two more cases of the rule in `policy.rs` or by letting the lookahead compare "this first" with "the land first" when such a play is on offer. It makes Mono-Green and Selesnya Landfall a little stronger, and the creature decks already win too often against the spell decks. It is the first thing to do when pilot work resumes, measured by side on the development decks as before. (Built the same day with the second study's fix, in the lookahead: `2026-12-15-control-seat-study.md`, "The land-order fix".)
- **Land abilities, crew and protection in the rule policy.** They would change every pilot's games through the turns played inside a lookahead, in a direction nobody has measured.
- **Colours in the strategic model's inputs.** It needs a refit, and the traced games gave no sign that colours kept a held sweeper from being cast. The Stock Up position stays as the failing test for it.
- **Writing and tracing best-of-three records.** Useful the next time someone needs to read a post-sideboard game. Nothing needs it today.

## Commands

```
hillsim positions positions/4c-green-boards.pos --check --seeds 300 [--foe greedy]
hillsim positions positions/4c-green-boards.pos --pilot skilled --seeds 100 --out results/2026-12-15-outside-play-study/positions-skilled.json
hillsim positions positions/4c-green-boards.pos --pilot skilled-fast --seeds 100 --out results/2026-12-15-outside-play-study/positions-skilled-fast.json
hillsim positions positions/4c-green-boards.pos --only "Warp before" --explain --threads 1 --seeds 1
hillsim trace ../harness/decks/meta-2026-12-14/mono-green-landfall.txt ../harness/decks/meta-2026-12-14/4c-control.txt --seed N
hillsim usage ../harness/decks/meta-2026-12-14/4c-control.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --games 100
```
