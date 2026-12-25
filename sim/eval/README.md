# One scorecard for any player

`hillsim eval --player NAME` scores a player on graded decisions and on full games, and prints one scorecard. A player is anything with a pilot name:

| Player | Name |
| --- | --- |
| A built-in pilot | `skilled`, `skilled-fast`, `pilot`, `greedy`, `random`, `mcts:N` (`../README.md`, "Pilots") |
| A trained pilot | the name its code registers in `src/pilot.rs` (`net:FILE` for the self-play agent) |
| Another program: a language model, a policy in Python, a person | `ext:COMMAND` (below) |

Every one of them sits in the same seat, so the numbers compare.

```
cd sim && cargo build --release
./target/release/hillsim eval --player skilled --out card.json
./target/release/hillsim eval --player "ext:python3 eval/players/random_player.py"
```

## What is scored

**Graded decisions.** The test positions in `positions/` (`positions/README.md`): a board, the play a strong player makes there and the plays to avoid. The player plays the seat for a turn or two and passes when it made the play. The score is the mean share of seeds passed, with a line for each principle. `--seeds` (default 20) matters for a pilot that samples; a program that answers the same way every time needs 1.

**Full games.** The player pilots each deck against each pilot of a ladder (`random`, `greedy`, `pilot`, `skilled-fast`, `skilled`): every ordered pairing of the decks, `--pairs` seat-swapped seed pairs each (default 10, two games a pair). The player holds each side of every pairing equally often, so the decks' strengths cancel: a player as good as the pilot it faces scores 50%. The default decks are four development decks, one of each way to play: Mono-Green Landfall, Izzet Prowess, Dimir Midrange, 4c Control. Games are single games on the main decks.

**Rating.** `eval/ladder.json` holds the ladder's ratings, fitted from its own round robin on the default decks (Bradley-Terry, in Elo points, `random` at 0). The player's rating is the one at which its results against the ladder are most likely, with a 95% range. Refit after a change to a ladder pilot: `hillsim eval --fit-ladder --pairs 40` (4.5 minutes on 4 cores). A scorecard notes when the ladder was fitted on other decks.

**Faults.** For a program: the decisions it was asked and the answers that could not be used. A scorecard with more than a few faults measures the program's plumbing, not its play.

`--against DECK...` splits the decks in two groups: each deck of `--decks` plays only the decks of `--against`, both ways round (spell decks against creature decks, say). The JSON lists every game (`game_list`: decks, seed, seat, result), so two players' scorecards on the same options compare deal by deal.

With `HILLSIM_EVAL_LOG=FILE` set, each full game is also appended to FILE as it ends, so a run with a slow player can be read while it plays.

The rule a scorecard follows:

- Each ladder pilot and each pairing of decks has its own seeds, so no deal repeats inside a run. A run with the same `--seed` replays the same deals: give a program that remembers across runs another `--seed`.
- Development decks only. A held-out deck (`../README.md`, "Calibration") is refused.
- Every seed is below 2^40. The self-play trainer sets bit 63 of every training seed, so no eval game is a game an agent trained on.
- Positions from recorded team games are not in this repository. Score the development seats with `--recorded DIR` (reported apart). Score a held-out seat with `--held DIR --round NAME`: only its summary lines are printed and kept, and a ledger in DIR (`eval-ledger.jsonl`) refuses a second scoring of the same player in the same round, finished or not. The ledger goes by the player's name as given (for a program, its command) and lives beside the first path: it keeps an honest run honest and is not a lock.

The public positions were written while the skilled pilot was being built, and it was tuned on them: its score there flatters it. Treat them as a development set for any pilot tuned in this repository, and as a fair test for a player that never saw them.

## Reference scores (2026-12-25)

20 seeds a position, 10 seed pairs a pairing (320 games against each ladder pilot). Reports in `results/2026-12-25-eval/`, write-up in `results/2026-12-25-eval.md`.

| Player | Graded decisions | vs skilled-fast | vs skilled | Rating |
| --- | --- | --- | --- | --- |
| random | 34% | 2% | 0% | -5 |
| greedy | 36% | 16% | 7% | 264 |
| pilot | 38% | 16% | 7% | 261 |
| skilled-fast | 72% | 48% | 28% | 576 |
| skilled | 85% | 73% | 54% | 748 |

A random player passes a third of the positions, because many only ask the seat not to do something. Read a decisions score against that floor.

## A program in the seat: `ext:COMMAND`

hillsim starts COMMAND through `sh -c` once a game, writes JSON lines to its standard input and reads JSON lines from its standard output. Standard error goes to the terminal.

A decision:

```json
{"type": "decision", "protocol": 1, "game": "g12", "n": 3, "you": "P1", "turn": 7, "step": "PrecombatMain",
 "kind": "PriorityAction", "about": "",
 "view": "Turn 7, PrecombatMain, P1's turn, priority P1. You are P1.\nYou (P1): 20 life, ...",
 "options": ["cast Centaur Courser", "cast Llanowar Elves", "pass"],
 "log": ["--- Turn 7, You's turn ---", "[PrecombatMain]"],
 "cards": ["Centaur Courser {2}{G} | Creature - Centaur Warrior | 3/3"],
 "deck": ["24 Forest", "4 Llanowar Elves"]}
```

- `view` is the game as the seat may see it: both battlefields, graveyards, the stack, its own hand, and of the other hand only the count and cards revealed to it.
- `options` are the legal choices. The answer is an index into them, from 0.
- `about` says what the decision concerns where the options alone don't: which attacker a target is for, which card's optional effect.
- `log` is what happened since the seat's last decision, as the seat saw it.
- `cards` has the rules text of each card the seat sees for the first time in this game.
- `deck` comes with the first decision only: every card the seat owns in this game, with counts.

The answer is one line: `{"choice": 2}`. It may repeat the question's number (`{"choice": 2, "n": 3}`); an answer with another number is a fault. A line the program prints before it is asked is thrown away and counted as a fault, so a program must print nothing but answers.

When the game is over the program gets `{"type": "over", "game": "g12"}` and its input closes. The result is in the scorecard, not in the message.

A decision with one option is not asked. An answer that is not JSON, is out of range or takes longer than `HILLSIM_EXT_TIMEOUT` seconds (default 120) is a fault: the first option is taken, and after a timeout or a dead program every later decision of that game is a fault too. Games run in parallel, one program each (`--threads` sets how many).

`eval/players/random_player.py` is the whole protocol in fifteen lines.

## A language model with no API key: `eval/players/desk.py`

The desk holds each decision as a question on disk until something answers it, so an agent with a shell (a Claude Code subagent, or a person) can play:

```
HILLSIM_EXT_TIMEOUT=3600 ./target/release/hillsim eval --player "ext:python3 eval/players/desk.py seat /tmp/desk" --pairs 0 --seeds 1 --threads 8 &
python3 eval/players/desk.py next /tmp/desk                 # the open questions, as text
python3 eval/players/desk.py answer /tmp/desk g3=1     # answer; prints what is open next
```

`--shard I/N` on `next` and `answer` gives each of N answerers its own games, and `--game NAME` one game. Every question and answer is kept in `DIR/transcript.jsonl`. Give the answerer the two commands and nothing else: the position files name the wanted plays.

The first trial (2026-12-25, Claude subagents, one pass over the 90 positions, and eight full games for Fable against `skilled`) is in `results/2026-12-25-eval.md`.

## Not covered yet

- The game table's bot plays on the other engine (Phase) and cannot sit in this seat. Scoring it here needs positions and games set up on Phase from the same files.
- Best-of-three with sideboarding: the games here are game 1 only.
- A choice among the other player's cards (a look at their hand) names cards whose rules text the program was not sent.
- A program cannot choose which lands pay for a spell (the engine taps for it), and the engine's event text has rough edges a model noticed (`results/2026-12-25-eval.md`, "What the models said about the seat").
