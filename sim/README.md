# hillsim: simulated matchups

Plays the team's decks against each other in best-of-three matches on the team's fork of [Antikythera](https://github.com/Epistemic-Technology/Antikythera) (`engine/antikythera`), many times, with seeded determinism, and reports match win rates and match points with intervals, with game 1, games 2–3, play and draw splits. Decks sideboard between games by the workspace's frozen guides, or by a default plan where no guide fits. Results go to the workspace's Matchups page under "Simulated", apart from matches people played.

## Run

```
cd workspace && npm run sim:guides -- ../sim/guides.json https://mtg-hillengine-production.up.railway.app
cd ../sim && cargo build --release
./target/release/hillsim run ../harness/decks/azorius-momo-a.txt ../harness/decks/jund-sacrifice.txt ../harness/decks/mono-green-landfall.txt --guides guides.json --trust ../harness/card-trust/standard.tsv --out report.json
cd ../workspace && npm run sim:push -- ../sim/report.json http://localhost:8787
```

`hillsim board DECK... --guides guides.json` prints each deck's sideboard plan against each other deck without playing.

`run` plays every pairing of the decks given, then an identical-list control for each deck. Options:

| Option | Default | Meaning |
|---|---|---|
| `--unit U` | `bo3` | `bo3` for best-of-three matches, `game1` for single games. |
| `--pairs N` | 1200 | Seed pairs per pairing (two matches or games each). 1,200 pairs give about ±2 points. |
| `--seed S` | 1 | First seed. |
| `--pilot P` | `pilot` | Pilot for every deck: `pilot`, `pilot-aggro`, `greedy`, `random`, `mcts:N`. |
| `--pilot-for NAME=P` | | Pilot for one deck (NAME is the file name without `.txt`). |
| `--controls N` | 1000 | Matches (or games) in each identical-list control. 0 skips them. |
| `--trust FILE` | | Card trust file, `harness/card-trust/standard.tsv`: tab-separated `name`, `status`, `note`. `verified` and `fixed-in-fork` count as trusted. |
| `--board M` | `guides` | Sideboarding in games 2 and 3: `guides` (a frozen guide where one fits, else the default plan), `default` (the default plan for every deck) or `none`. |
| `--guides FILE` | | Guide file from `npm run sim:guides`. Repeatable. Without one, `guides` means the default plan everywhere. |
| `--core-outs N` | 4 | Threat and engine copies the default plan may take out. |
| `--games-csv` | | Also write every game as CSV. |
| `--threads N` | all cores | Results don't depend on it. |

With the team password set on the server, `export TEAM_PASSWORD=...` before `sim:guides` and `sim:push`.

On a 4-core cloud box, four decks in best of three (six pairings, 14,400 matches) plus four 2,000-match controls take about 35 seconds with `pilot`. `mcts:50` costs about 4 to 6 core-seconds a game, so keep it to small checks.

## How a study is built

- **Best of three** (`antikythera-match`). Each seed is played as two matches, one with each deck on the play in game 1. After that the loser of a game chooses, and the pilots always play first. The pair is the sampling unit: the interval is a normal interval over pair scores. Match points (3 a win, 1 a draw) are the spec's primary endpoint.
- **Sideboarding** (`src/board.rs`). Before each game after the first, each deck switches to its configuration for the side it will be on. Since the pilots always play, the loser of the last game is on the play (after a drawn game, whoever chose last chooses again), so the side is known before the choice; the report counts any game where that was wrong (there should be none).
  - A deck uses the newest frozen guide in the guide file whose version has exactly its 75. The branch is the one for the opponent (matched by the opponent's workspace deck name or file name, ignoring case and punctuation) on that side, or for either side, else the unknown-opponent branch. Branches with a condition are skipped, since the simulator can't tell whether it holds; the guide compiler guarantees a plain fallback.
  - Without a frozen guide, the **default plan** (`default-v3`): each card gets a role from its Oracle text (creature removal, sweeper, counterspell, discard, artifact and enchantment removal, graveyard hate, lifegain spells) and a score against the opponent's registered main deck (its creature count, instants and sorceries, artifacts and enchantments, graveyard use, curve). A counterspell is scaled by the share of the opponent's spells its words let it counter (Flashfreeze against a deck with no red or green cards is worth nothing). Targets of the card's own side ("target creature you control") and additional costs don't count. The best sideboard cards replace the weakest situational main-deck cards one for one while the score gain is at least 0.5, eight swaps at most. Situational means an instant or sorcery with a role, or a noncreature permanent all of whose abilities have one. Threats and engines (creatures, planeswalkers, The Ooze, a Case) can go out too, but only for a gain of at least 0.6 and at most four copies (`--core-outs N`; 0 keeps them all). Threats are scored for the matchup: expensive ones lose value against aggro, planeswalkers and bigger creatures gain against control; among equals the more expensive card goes first. About one pairing in seven still makes no swap. It sees the opponent's whole main deck, which a player who has seen one game doesn't. It's a guess: check it with `hillsim board`, and freeze a guide in the workspace where it matters.
  - Each configuration is checked like a registered deck: the same 75, at least 60 in the main deck, and for guides at most 15 in the sideboard. A guide that doesn't apply falls back to the default plan, with a note in the report.
  - Guide card names are compared like the workspace compares them (accents, curly apostrophes, split-card spacing), front face only. If the same 75 is registered more than once, the version with the most recently frozen guide is used.
  - The report gives each side's plan (source, guide id and version, branch per side, cards in and out, main and sideboard counts, and how many post-board games each configuration was played in), and a caveat line. The mode and the plans are part of the study id, and the digest covers which seats sideboarded (unchanged when nobody did), so a changed guide or plan gives a new study and replays stay exact.
  - In the workspace, results with different sideboarding (guides, default, none) are separate grids, like different pilots. Each cell says how both sides sideboarded.
  - The identical-list control sideboards both seats with the deck's plan against itself; the control says how.
- **Single games** (`--unit game1`). Each seed is played twice with the decks' seats swapped; the engine flips for the play from the seed, so each deck is on the play in one game of the pair.
- **Identical-list control.** Each deck plays itself with seats fixed. Seat 0 should win half. A failed control points to a pipeline, engine or pilot bug. With a 95% interval, about one control in twenty fails by chance, so rerun a failure on fresh seeds (`--seed`) with more matches before hunting a bug.
- **Accounting.** Every match or game ends with a result or as unresolved: a game that hit 50,000 decisions (the match crate counts it as a drawn game; hillsim counts the match as unresolved, never as a draw) or an engine or pilot fault. Seeds and messages are kept to reproduce. Pairs with one unresolved member are left out of the interval, and the report gives the range the win rate could take if every unresolved one went one way.
- **Replay check.** The first tenth of the pairs (at most 20 in best of three, 50 for single games) are played again and must match game for game. Each study also has a digest over every game, which a rerun must reproduce on any thread count.
- **Study id.** A hash of the deck lists, pilots, unit, seeds, game cap, hillsim sources, engine commit and card database hash.
- **Card trust.** Each side lists its main-deck cards not marked verified. Without a trust file every card counts as unchecked.

Every result is labeled exploratory simulation: the pilots haven't been measured against people.

## Pilots

`pilot` is Antikythera's one-ply greedy agent plus a mulligan rule (keep 2 to 5 lands at seven and six, keep any five) and a bottom choice (a land if more than half the hand is land, else the most expensive spell). `pilot-aggro` also attacks with everything when its creatures kill in two swings and its clock beats the opponent's. `greedy`, `random` and `mcts:N` are the engine's stock agents, there to check that a finding holds across pilots.

The first controls found a seat bias in greedy (helpful player-targeted spells such as Practiced Offense were aimed at player 0 from both seats). It is fixed in the fork.

## Not yet

- **Pilots that use sideboard cards well.** The one-ply pilots tap out rather than hold up counterspells, so a plan that brings in counters can look worse in sims than it is.
- **Unverified-card exposure per game** (share of games where an unverified card was actually played) needs the event log; today a card counts if it is in the deck.
