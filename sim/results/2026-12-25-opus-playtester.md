# Opus 5.6 playing both seats: 4c Control against Mono-Green Landfall (2026-12-25)

## The question

The simulator has 4c Control winning about 25% of games against Mono-Green Landfall. Public results say about 45%. Does a strong model playing both seats land nearer the public number, does its play teach the team something, is medium effort enough, and can a critic find the mistakes afterwards?

The numbers to beat, the games and the pass marks were written down before the first game (`PLAN.md` with the records, see Files).

## Method

- `hillsim duel` (new, `src/duel.rs`) runs a game between two players at a shell. Each seat is its own agent and sees only its own cards, the board and the log.
- 40 games. Games 1 to 16: 8 deals, each played twice, high effort against medium with the decks swapped between efforts. Games 17 to 24: 8 more deals at high effort. Games 25 to 40: 16 deals with both decks sideboarded by Opus. Control was on the play in half.
- Deals were spread by how often the simulator won them.
- A fresh critic for each seat of games 1 to 16 read the game from that seat's view, a part at a time, without the result, and named the decisions it would have made differently.
- A claim was tested by playing both options out from that decision with the `skilled` pilot in both seats and hidden cards dealt afresh, 120 or 200 times. Decisions met inside an event, such as a library search, can't be dealt afresh and kept the true cards: 3 of the 42 judgement claims and 2 of the 33 unflagged decisions.

## Win rate: unclear, leaning too high

| Games | Control wins | Simulator, same deals |
| --- | --- | --- |
| All 40 | 23 (57.5%, range 41 to 73%) | 38% |
| 1 to 24, main decks | 16 of 24 (67%) | 40% |
| 25 to 40, sideboarded | 7 of 16 (44%) | 35% |
| 17 to 40, after the interface fixes | 13 of 24 (54%) | 36% |

The plan called 14 to 21 wins a pass and 22 to 25 unclear, so 23 is unclear. Opus won 20 points more than the simulator on the same deals (range 1 to 38). It is 12 points above the public rate, which 40 games can't tell from chance.

The deals turned out kind to Control. The simulator wins 26% of random main-deck deals and 38% of sideboarded ones, 31% in this mix, against 38% here. Correcting for that puts Opus at about 55%. The fit behind that number is rough.

Two things pushed the first 16 games towards Control. A passing command skipped a whole turn in nine seats, five of them Green's, and automatic payment tapped lands Green wanted to attack with. Both were fixed for games 17 to 40.

## High against medium effort: no difference seen

Eight wins each. Medium used no fewer tokens (126,000 a seat against 120,000), because most of a seat's cost is the game itself. Critics' claims that held up: 15 at high, 17 at medium, 16 seats each. Medium had more errors that were clear beyond noise (9 against 5). Sixteen games would only show a large difference.

## The critic: useful

| | tested | the other option did better | average gain |
| --- | --- | --- | --- |
| Claims with confidence 60 or more | 30 | 25 (83%) | +6 points |
| All claims about judgement | 42 | 32 (76%) | +5 points |
| Decisions no critic flagged | 13 | 3 (23%) | -2 points |

The last row took 33 decisions at random that no critic flagged and compared the player's choice with the pilot's; in 20 they were the same. The bar was 60% and clearly above unflagged decisions, so the critic passes. Most single claims are smaller than the noise of 200 playouts: 14 of the 42 were better beyond doubt and 4 were worse. Nine more claims were skipped turns, which are interface slips.

Its costliest find was worth 55 points: Control tapped out at 12 life, and Green tapped its hasty land to pay for a warp instead of three spare Forests (game 14, decision 24).

The players' own accounts were less reliable. Several Green players blamed a loss on their last attack into Monks, and several Control players on tapping out for Stock Up. Replayed, attacking beat staying home on 15 of 21 turns, and Stock Up beat holding mana in 4 of 4.

## What the games teach

The guide for the team is a separate document, linked from the project. Its advice was tested where a test was possible:

| Advice | Test | Result |
| --- | --- | --- |
| Control: Stock Up on turn four, even tapped out | 4 turns, against passing | better in 4, by 10 to 28 points |
| Control: Tablet of Discovery on turn three or four | 5 turns, against passing | even |
| Control: hold Jeskai Revelation for Green's turn | 20 turns, against casting it in the main phase | better in 12, worse in 4, +8 points |
| Green: attack into Monks | 21 turns, against no attack | better in 15, worse in 4, +9 points |
| Green: warp Harmonizer or pay four | 16 turns where the player warped | about even; pay four when nothing can attack (2 claims, 14 and 23 points) |
| Control's sideboard plan, against Green's main deck | 400 games | 40%, against 34% for the default plan and 26% with no swaps |
| Green's sideboard plan, against Control's | 400 games | takes back 1 point |

Inevitable Defeat aimed at Sapling Nursery did nothing in 11 of 16 casts.

Four pieces are not in the project's earlier notes on this matchup (Stock Up, Revelation, attacking into Monks, Control's plan), so the guide meets the bar of three. Whether it helps is for the team to say.

## Limits

- The playouts use a pilot that plays Control badly. A line that needs good play afterwards is undervalued, so trust directions more than sizes.
- The advice came from the same games it was tested on.
- One model played both seats. A blind spot it has would show on both sides.

## Cost

About 13 million tokens: 9.8 million for the 80 seats and 3.4 million for the 32 critics. A game takes 5 to 20 minutes, and 8 at a time ran without trouble.

## What the players said about the engine

- Lands with one mana ability can't be tapped by hand, so a player can't reserve colours. In game 29 automatic payment for Tablet used the only black source and stranded Inevitable Defeat; in game 36 it paid for Great Hall's animation with the Hall being animated.
- Crewing doesn't ask which creatures to tap. It took an attacker over an elf three times.
- Consult the Star Charts cast with Flashback is not offered its kicker. Elven Passage offers to behold an Elf when there is none. Earthbender Ascension asks for a target below four counters.
- The card Cori Mountain Monastery exiles isn't named to its owner until it can be played.

None of these was checked against the rules here.

## Files

Records of all 40 games, the plan, the players' and critics' briefs, the critics' findings, every playout and the scripts: `/mnt/project-files/eval/2026-12-25-opus-playtester/`. Games 1 to 16 replay on this engine; games 17 to 40 ran with the payment changes of pull request 217 and replay only with them. These records hold option numbers without their text, so the wrong engine may misread one without an error; records made from now on hold the text and refuse.
