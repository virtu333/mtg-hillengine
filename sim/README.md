# hillsim: simulated matchups

Plays the team's decks against each other on [Antikythera](https://github.com/Epistemic-Technology/Antikythera), many times, with seeded determinism, and reports game win rates with intervals. Results go to the workspace's Matchups page under "Simulated", apart from matches people played.

## Run

```
cd sim && cargo build --release
./target/release/hillsim run ../harness/decks/azorius-momo-a.txt ../harness/decks/jund-sacrifice.txt ../harness/decks/mono-green-landfall.txt --trust ../harness/card-trust/standard.tsv --out report.json
cd ../workspace && npm run sim:push -- ../sim/report.json http://localhost:8787
```

`run` plays every pairing of the decks given, then an identical-list control for each deck. Options:

| Option | Default | Meaning |
|---|---|---|
| `--pairs N` | 1200 | Seed pairs per pairing (two games each). 1,200 pairs give about ±2 points. |
| `--seed S` | 1 | First seed. |
| `--pilot P` | `pilot` | Pilot for every deck: `pilot`, `pilot-aggro`, `greedy`, `random`, `mcts:N`. |
| `--pilot-for NAME=P` | | Pilot for one deck (NAME is the file name without `.txt`). |
| `--controls N` | 1000 | Games in each identical-list control. 0 skips them. |
| `--trust FILE` | | Card trust file: tab-separated `name`, `status`, `note`, statuses `unsupported`, `compiles`, `tested`, `verified`. |
| `--games-csv` | | Also write every game as CSV. |
| `--threads N` | all cores | Results don't depend on it. |

With the team password set on the server, `export TEAM_PASSWORD=...` before `sim:push`.

On a 4-core cloud box, four decks (six pairings, 14,400 games) plus four 2,000-game controls take about 14 seconds with `pilot`. `mcts:50` costs about 4 core-seconds a game, so keep it to small checks.

## How a study is built

- **Seat-swapped pairs.** Each seed is played twice with the decks' seats swapped. The engine flips for the play from the seed, so each deck is on the play in exactly one game of the pair. Play and draw are balanced exactly. The pair is the sampling unit: the interval is a normal interval over pair scores.
- **Identical-list control.** Each deck plays itself with seats fixed. Seat 0 should win half. A control that fails is a pipeline or pilot bug, and results with that deck and pilot should not be used.
- **Accounting.** Every game ends as a win, a draw, unfinished (50,000 decisions, never counted as a draw) or an engine error, with seeds and messages kept to reproduce. The report gives the range the win rate could take if every unresolved game went one way.
- **Replay check.** The first tenth of the pairs (at most 50) are played again and must match game for game. Each study also has a digest over every game, which a rerun must reproduce on any thread count.
- **Study id.** A hash of the deck lists, pilots, seeds, game cap, hillsim version and engine commit.
- **Card trust.** Each side lists its main-deck cards not marked verified. Without a trust file every card counts as unchecked.

Every result is labeled exploratory simulation: the pilots haven't been measured against people, and no card is verified yet.

## Pilots

`pilot` is Antikythera's one-ply greedy agent plus a mulligan rule (keep 2 to 5 lands at seven and six, keep any five) and a bottom choice (a land if more than half the hand is land, else the most expensive spell). It also fixes a greedy bug the control found: greedy scores every player equally as the target of a helpful player-targeted spell such as Practiced Offense, so both seats aimed it at player 0, and seat 1 buffed its opponent (seat 0 won 72% of the Azorius mirror). `pilot-aggro` also attacks with everything when its creatures kill in two swings and its clock beats the opponent's. `greedy`, `random` and `mcts:N` are the engine's stock agents, there to check that a finding holds across pilots.

## Not yet

- **Best of three.** Game 1 only: no sideboards, no play/draw choice, no match points. The "Add match structure to Antikythera" work adds these; the report already has `matches` and `post_board` fields for them.
- **Engine fork.** The engine is pinned by git commit. Switch `Cargo.toml` to the vendored fork at `engine/antikythera` when it is on main.
- **Card trust file.** `harness/card-trust/standard.tsv` comes with PR #5. Its fork-only statuses (fixed-in-fork, known-bug) count as unverified here.
- **Unverified-card exposure per game** (share of games where an unverified card was actually played) needs the event log; today a card counts if it is in the deck.
