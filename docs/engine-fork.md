# Our Antikythera fork

Antikythera (https://github.com/Epistemic-Technology/Antikythera, MIT) is
vendored at `engine/antikythera/` as a git subtree of upstream commit
`ee7b1e9a0`, with upstream history. Edit it in place. To send a change
upstream, split it out:

```
git subtree split --prefix=engine/antikythera -b aky-upstream
```

and open a PR from that branch against upstream, or export single commits
with `git format-patch --relative=engine/antikythera`.

To pull a newer upstream:

```
git subtree pull --prefix=engine/antikythera https://github.com/Epistemic-Technology/Antikythera main
```

## Build and run

```
cd engine/antikythera
cargo build --release -p antikythera-cli
./target/release/aky match --deck1 ../../harness/decks/azorius-momo-a.txt \
  --deck2 ../../harness/decks/jund-sacrifice.txt --matches 200 --alternate \
  --out matches.jsonl --workspace-out ingest.jsonl
./target/release/aky verify matches.jsonl
```

`aky match` takes deck files with sideboards (Arena or MTGO text) and
baseline agents (`random`, `greedy`, `first`, `mcts`). `--alternate` puts
seat 0 on the play in game 1 of even-numbered matches and seat 1 in odd
ones, instead of a coin flip. `--no-checkpoints` skips the state digests.

## What the fork adds

**Engine hooks (antikythera-core).** `GameConfig` gains `starting_player`
(who plays first, when chosen) and `sideboards` (cards outside the game,
so wishes and The Holodeck work in ordinary games, not only scenarios).
Both default to empty. The coin is still flipped when the starting player
is given, so the rest of the game's random stream is the same either way.
Existing configs, records and replays are unchanged: on the three bake-off
pairings, `aky sim` gives identical results before and after, and
executes the same number of instructions.

**Game record.** `GameRecord` gains `starting_player`, `sideboards`,
`card_db` (SHA-256 of the card corpus, `antikythera_dsl::card_db_hash`)
and `checkpoints`: state digests (`antikythera_core::digest`) at given
action indices. `GameRecord::verify` replays a record and returns the
first checkpoint whose digest differs. That is the tool for checking
determinism across machines: run matches on one machine, `aky verify` the
file on another. The digest covers turn, step, players, zones in order,
battlefield and stack objects, the state version counter and the random
stream position; it is a fixed-width FNV-1a, so it is the same on every
64-bit platform. The match layer takes a checkpoint at the start of every
turn and at the end of the game, which costs about 2% of game time.

**Matches (new crate antikythera-match).** `play_match` plays best-of-N
between two `MatchDeck`s (name, main, sideboard). The rules it follows:

- Game 1: a coin flip from the match seed picks who chooses play or draw,
  unless the caller fixes the seat on the play (`game1_on_play`).
- Later games: the loser of the previous game chooses. After a drawn game
  the player who chose for it chooses again (MTR 2.2).
- Between games each pilot may sideboard. The new configuration must be
  the registered 75 with a main deck of at least `min_main` (60). An
  illegal one aborts the match. Play/draw is chosen after sideboarding.
- The match ends at a majority of `best_of` game wins or after
  `max_games` games. Drawn games don't count toward `best_of`. At the cap,
  more game wins takes the match; equal is a drawn match.
- A game stopped at the decision limit (a harness cap, 50,000) counts as a
  drawn game and is recorded as `decision_limit`. An engine panic or a
  seat error ends the match as `aborted`, with the message kept.

Each game's seed and each pilot's per-game seed derive from the match
seed, so a match replays from its seed, decks and pilots. Seeds stay
below 2^53 so JSON readers that use doubles keep them whole.

**Pilots.** A `Pilot` supplies a seat controller for in-game decisions
(mulligans included; any `Agent` is one), and may override
`play_or_draw`, `sideboard`, and `start_game` (called with the pilot's
seed for that game). `AgentPilot::new("greedy")` wraps a baseline agent
that always plays and never sideboards. `MatchView` gives a pilot the game
number, wins so far, the games played, and both deck names; the
opponent's list stays hidden.

**Match record.** `MatchRecord` (JSON, `schema: 1`) holds the engine
version, card-DB hash, match seed, both registered decks with a hash,
pilot names, every game (number, seed, seat on the play, who chose and
what, end, turns, decisions, mulligans, whether each seat had
sideboarded, and the full `GameRecord`), game wins, and the match end.

**Workspace mapping.** `antikythera_match::ingest::to_workspace` turns a
match record into the body of the workspace's `POST /api/ingest/match`:
engine `antikythera` with version `<engine>+cards.<hash prefix>`, a record
id hashed from the match seed, decks, pilots and match length, the format
(`--format`, default `standard`), the registered 75 per seat, and
per game the seat on the play, the winner (null for a draw or the
decision limit), turns, seed and end reason. An aborted match is sent as
`complete: false` so it never counts. `aky match --workspace-out` writes
these bodies, with players named `sim:<agent>`. Simulated results are
meant for a separate sim-results endpoint, which the matchup-simulator
work owns, so they never mix with human matches.

**Greedy agent fix.** For a helpful spell that targets a player
("+1/+1 counter on each creature target player controls"), greedy scored
both players alike and took player 0 from either seat, so seat 1 buffed
its opponent. In an Azorius Momo mirror seat 0 won 72%. Greedy now aims
those spells at itself; the mirror is 295 to 305 over 600 games. This
changes greedy games where such a spell comes up, so `aky sim --agent
greedy` results can differ from upstream's; random-agent results don't.

Measurements are in `harness/results/match-2026-12-13.txt`.

**Condition counts stop early (2026-12-15).** `GameState::condition_now`
counted every permanent matching a filter ("if you control a Forest",
"two or more other lands") even when the answer was already settled.
It now stops at the number the comparison needs. The filter has no side
effects, so games are the same: every hillsim study digest on the
development decks is unchanged, at one and four threads. It was the
costliest part of the legal-move check in hillsim's lookaheads (about a
fifth of game time before, a twelfth after). A one-function patch;
upstream can take it as is.

## Not done

- Engine choices that belong to the player (crew and saddle creatures,
  forage, which counter to remove, token-replacement order; see
  `KNOWN-ISSUES.md` section 1). These are card correctness work.
- Companions (declaring one, and its deck-building condition).
- Tournaments (Swiss, cuts) on top of matches.
- A run of `aky verify` on a second machine.

## Sending it upstream

The core hooks (starting player, sideboards in `GameConfig`, record
fields, the digest, `card_db_hash`) and the greedy fix are small and
general; they fit upstream's own plan for matches (design.md §9.6 item 1)
and could go up as one PR. The match crate could follow as a second PR if
upstream wants this shape for it; its rules follow the MTR and it adds no
dependency beyond the workspace's own.
