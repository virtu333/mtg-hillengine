# Decision logs (training data)

Games between people on the team Phase server record every decision a player makes, so the data can later train or evaluate agents: imitation of how the team plays, preference learning from lines taken versus not taken, and pairing decisions with the mistakes the team flags in match notes.

## What is recorded

Only two-player games where both seats are people. AI games are not recorded. A game abandoned before a result is set aside on the server as `*.unfinished.jsonl` and not sent.

On the server (`PHASE_DECISIONS_DIR`, `/data/decisions` on Railway), each match gets one JSON-lines file:

| Line | Holds |
|---|---|
| `start` | Log format version, engine version, `build` (git commit of the image), game code |
| `snap` | The full game state, written before the first decision and again whenever the state changed without a recorded decision (a takeback, a server restart, a sandbox edit). Replay always starts from the latest snapshot. |
| `act` | One accepted action: `actor` seat, `action` (Phase's `GameAction`), game number, turn, step, `ms` (time since the position last changed), and two checks for replay (`revs`, `fp`) |
| `takeback`, `concede` | Markers. The exporter flags the decisions a takeback undid: the requester's last game action and everything after it (or, for a rewind to a turn, everything from that turn on). |
| `end` | `recordId` (same id as the workspace match), seats with names and 75s, game results |

Snapshots contain hidden information (both hands, library order). That is what makes exact replay possible. The exporter below turns a file into rows that carry only what the acting player could see.

A typical match log is about 1 MB raw, mostly snapshots, and much smaller gzipped. When the match ends, the server gzips the file to `{recordId}.jsonl.gz` and sends it to the workspace (`POST /api/ingest/decisions?recordId=…`, same token as match reports). Matches and logs wait in an outbox on the server volume (`{PHASE_DECISIONS_DIR}/outbox`) until the workspace takes them, so a workspace outage or redeploy loses nothing. The gzipped copy stays on the server volume too.

## Getting it out

From the workspace, as an admin (signed in, or with the workspace's `ADMIN_TOKEN` as a bearer token; the team password can send logs but not read them):

- `GET /api/export/decisions.jsonl`: one line per log with the matching workspace match: date, session, mode (controlled, exploration, …), seats (player, deck, version), each game's winner, play/draw, loss reason and note, the match's loss reasons, notes and tags. Seat 0 in the log is side A of the match.
- `GET /api/decisions/{recordId}/log`: the gzipped log.

## Turning a log into training rows

`phase-decisions` replays a log with the engine and writes one JSON line per decision:

```sh
docker run --rm -v "$PWD:/w" --entrypoint phase-decisions ghcr.io/virtu333/phase-server:<build> \
  --cards /opt/phase/card-data.json /w/LOG.jsonl.gz > rows.jsonl
```

Use the image whose tag matches the log's `build` so the engine and card data are the ones the game was played with. From a checkout: `cargo run -p phase-server --bin phase-decisions -- --cards card-data.json LOG.jsonl.gz`.

Each row has:

| Field | Meaning |
|---|---|
| `actor`, `g`, `turn`, `phase`, `ms` | Who decided, in which game, turn and step, after how long |
| `view` | The acting player's view of the state: the same per-player filter the server uses for what it sends that player. No opponent hand, no library order. |
| `legal` | The engine's legal actions for that player at that point. Some action classes (attacks, mana payment) are combinatorial, so `chosenListed` says whether the chosen action is in the list. |
| `action` | What the player did |
| `winner`, `won` | Result of that game, filled in once it ended |
| `takenBack` | A takeback undid this decision (the requester's undone action is a useful signal for preference learning) |

`--no-view` and `--no-legal` make much smaller rows. A full row is about 130 KB, almost all of it `view`.

Replay is checked at every step. If an action does not reproduce the recorded result, the exporter skips rows until the next snapshot and reports how many decisions were not replayable on stderr, so a mismatch never produces wrong rows.

## Turning a log into positions for the simulator

`phase-decisions --cards card-data.json --positions LOG.jsonl.gz > positions.jsonl` writes a header line and then one line per position (`"t":"position"`, schema 1; the types are in `engine/phase/crates/server-core/src/position.rs`). `hillsim import-positions` turns them into test positions (`sim/positions/README.md`, "Recorded games").

A position is the board at a point where the stack is empty, no mana floats, no attack is under way, and a player has priority or is about to declare attackers. Cards are named by their Oracle names: nothing in a position is an id of this engine. There is one at the first such point of every turn, one at every such point where the player to act did anything but pass or change a setting, and one for each hand kept or sent back.

A board says most of such a point and not all of it. Effects that last until end of turn, delayed triggers, what was done earlier in the turn (a loyalty ability used, cards drawn), phased-out permanents, cards that may be cast from exile, copies and emblems are not written. A creature's power and toughness are, so a reader can tell where an effect it does not have changed them; `earlier` says what was played.

| Field | Meaning |
|---|---|
| `game`, `turn`, `active`, `step`, `decision` | Where the game stood, and who was deciding what (`priority`, `attack` or `mulligan`). Seats are `A` (seat 0 of the log) and `B`. |
| `turnStart` | The first point of its turn, with nothing played in the turn yet |
| `players.A`, `players.B` | Life, poison, energy, lands played this turn, and the cards of the battlefield, hand, graveyard, exile and library (true order, top first). A permanent says what a board needs to say: tapped, counters, what it is attached to, damage, whether its controller has not controlled it since their own latest turn began (`sick`: it can't attack or pay a tap cost as a creature; said of the other player's permanents too), what was chosen as it entered, and its power and toughness as this engine has them, for a reader to check its own against. |
| `legal` | The plays this engine offered the deciding player (`cast:Name`, `land:Name`, `activate:Name:index`, `pass`) |
| `earlier`, `window` | The plays of the turn before this point and from it to the end of the turn, both players', in order: spells cast (with targets, step, what was on the stack, X, and how it was cast where not in the usual way), lands, activated abilities other than mana abilities (with the ability's number), attackers, blocks. A play of another kind (crewing, equipping by its own action, turning a card face up) is there as `other` with the name of the log's action, so that the list is never taken for more than it is. Modes and optional costs are not written. Plays made with something on the stack get no position of their own; they are in the `window` of the point before. Passes and choices made as something resolves are not plays. |
| `windowComplete` | False where `earlier` and `window` may not be all the turn's plays: a decision of the turn could not be replayed, one in the rest of the turn was taken back, a player gave up the game before the turn ended, or the log stops in it |
| `winner` | Who won that game |

This is the full projection: both hands and both libraries. Treat a positions file like the raw log. The header keeps the two lists and the results, and leaves out who played them.

## Bot against bot

`phase-bot-games --cards card-data.json --a DECK.txt --b DECK.txt --out DIR [--games N] [--seed S] [--bot LABEL]` plays the bot against itself and writes each game to `DIR/A--B-sSEED.jsonl` in this format, with both seats marked as bots, so `phase-decisions` reads it like a recorded game. A deck file has one `N Card Name` line per card and a `sideboard` line where the sideboard starts. LABEL is a bot setting as the game client writes it (default `Medium+read=standard`). Game N of a run uses seed S+N; deck A takes seat 0 on an even seed and seat 1 on an odd one, and a seed plays the same game again. One JSON line per game (winner, turns, decisions) goes to standard output. From a checkout: `cargo run -p phase-server --bin phase-bot-games -- ...`; it is not in the server image.

What these games showed about the bot as a stand-in for recorded team games is in `sim/results/2026-12-19-bot-games.md` (it is not one: it wins less with the spell decks than the simulator's pilot does).

## Teammates know

Set `PHASE_RECORDING_NOTICE` on `phase-web` (for example "Games here are recorded for team training data.") and the multiplayer lobby shows that line.

## Not covered yet

- AI games, and Phase's browser-hosted (P2P) games, are not recorded.
- Rows hold the engine's full state view, which is large. A compact encoding for models is future work.
- The Antikythera side (`sim/`) reads positions (below, "Turning a log into positions") and not yet the exported rows.

## Blind review

The workspace's Review page turns one recorded decision into a prompt for a teammate. A curator picks a decision from a log; the reviewer sees only that player's side of the position, commits a play, a reason and a confidence, and only then sees what was played. "What happened next" shows the following turn and the game result. An admin records the outcome: keep plan, revise guide, run drill or investigate rule.

How it fits together:

- `server_core::review` replays a log to one decision. A decision is anchored by its **ordinal**, the number of `act` lines before it in the log file, with the line number as a cross-check. The exporter's row index is not used: it skips rows that fail replay, so it can shift.
- The prompt is an explicit allowlist built from the deciding seat's own projection (`filter_state_for_player`): names only for cards that seat sees face up, counts for hidden zones, object references renumbered in the order they appear (engine ids follow library order). History is the engine's public timeline for that game, with a card named only if the seat could see it just before or just after. No seed, raw action, result or the other seat's cards.
- If replay can't reproduce the decision, the position is unavailable, with the reason. Later positions open again after the next snapshot. Taken-back decisions can't be picked, and their lines are left out of the history and the reveal.
- `phase-server` serves `POST /review/index` and `POST /review/position?ordinal=N&line=L`. The workspace sends the gzipped log in the body. Both need `Authorization: Bearer $PHASE_WORKSPACE_TOKEN` and exist only when that variable is set. Replay runs on a blocking thread, one at a time, away from the game sessions.
- The workspace stores the prompt and the reveal (`reviews`, `reviewAnswers`) and returns the reveal only to someone who has answered, chosen "Show without answering", or picked the decision. The first answer is kept; later changes are stored as revisions.
- Raw logs (`/api/decisions/…/log`, `/api/export/decisions.jsonl`) are admin-only now. Members can still read match results on the match pages, so for them the blinding is on trust.

Setup: set `PHASE_SERVER_URL` on the workspace to the Phase server's address, for example `https://${{phase-server.RAILWAY_PUBLIC_DOMAIN}}`. The token defaults to `TEAM_PASSWORD`, which is what `PHASE_WORKSPACE_TOKEN` already holds; `PHASE_SERVER_TOKEN` overrides it. The Phase image must include this change, and a log replays best with the build it was recorded on.

Tests: `review::tests` checks the projection directly (different hidden cards and library order give the same prompt; a revealed card appears). `session::tests::review_positions_come_from_one_seat_and_survive_a_bad_segment` and `review_prompts_do_not_depend_on_unseen_cards` play a recorded game through the session and check the whole path, including a corrupted action and a log rewritten with different unseen cards.
