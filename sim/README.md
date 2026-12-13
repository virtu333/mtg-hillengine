# hillsim: simulated matchups

Plays the team's decks against each other in best-of-three matches on the team's fork of [Antikythera](https://github.com/Epistemic-Technology/Antikythera) (`engine/antikythera`), many times, with seeded determinism, and reports match win rates and match points with intervals, with game 1, post-board, play and draw splits. Results go to the workspace's Matchups page under "Simulated", apart from matches people played.

## Run

```
cd sim && cargo build --release
./target/release/hillsim run ../harness/decks/azorius-momo-a.txt ../harness/decks/jund-sacrifice.txt ../harness/decks/mono-green-landfall.txt --trust ../harness/card-trust/standard.tsv --out report.json
cd ../workspace && npm run sim:push -- ../sim/report.json http://localhost:8787
```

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
| `--games-csv` | | Also write every game as CSV. |
| `--threads N` | all cores | Results don't depend on it. |

With the team password set on the server, `export TEAM_PASSWORD=...` before `sim:push`.

On a 4-core cloud box, four decks in best of three (six pairings, 14,400 matches) plus four 2,000-match controls take about 35 seconds with `pilot`. `mcts:50` costs about 4 to 6 core-seconds a game, so keep it to small checks.

## How a study is built

- **Best of three** (`antikythera-match`). Each seed is played as two matches, one with each deck on the play in game 1. After that the loser of a game chooses, and the pilots always play first. Nobody sideboards yet, since no guide is wired in: post-board games are main-deck games. The pair is the sampling unit: the interval is a normal interval over pair scores. Match points (3 a win, 1 a draw) are the spec's primary endpoint.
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

- **Sideboarding.** The match crate supports it; hillsim needs to read sideboard guides (the workspace's compiled guides are the natural source).
- **Unverified-card exposure per game** (share of games where an unverified card was actually played) needs the event log; today a card counts if it is in the deck.
