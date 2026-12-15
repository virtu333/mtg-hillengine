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

## Teammates know

Set `PHASE_RECORDING_NOTICE` on `phase-web` (for example "Games here are recorded for team training data.") and the multiplayer lobby shows that line.

## Not covered yet

- AI games, and Phase's browser-hosted (P2P) games, are not recorded.
- Rows hold the engine's full state view, which is large. A compact encoding for models is future work.
- The Antikythera side (`sim/`) does not read these files yet. The row format above (view, legal actions, chosen action, outcome) is the shape to target there.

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
