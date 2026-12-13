# Engine adapter

The workspace records games from any engine through one endpoint. The engine never touches workspace data directly, so swapping phase-rs for XMage (or adding Forge) means writing a new adapter, not changing the workspace.

## The contract

`POST /api/ingest/match` with a `GameRecord` (defined in [`shared/engine.ts`](../shared/engine.ts)):

```json
{
  "engine": { "name": "phase-rs", "version": "0.4.1" },
  "recordId": "match-8c1f",
  "seats": [
    { "player": "Sam", "deckVersionId": "…" },
    { "player": "Ana", "deck": "4 Llanowar Elves\n…\n\n2 Duress\n…" }
  ],
  "games": [
    { "number": 1, "onPlay": 0, "winner": 0, "turns": 7, "seed": "…" },
    { "number": 2, "onPlay": 1, "winner": 1 }
  ],
  "complete": false,
  "sessionId": "…",
  "usedManualMode": false
}
```

- **Decks.** Send `deckVersionId` when the game was launched from the workspace. Otherwise send the list as Arena/MTGO text or `{ main, side }`. The workspace finds the registered version by hash. An unknown list is saved as a new gauntlet deck named "Unregistered list from …" so no game is lost.
- **Updates.** Send the same `recordId` after each game. The match is updated in place, and loss tags the team added are kept. Set `complete: true` when the match ends; only complete matches count.
- **Sessions.** With `sessionId`, the match joins that session and takes its mode. Without it, it goes to that day's "Engine games" exploration session, which never counts until someone moves it.
- **Counting.** `usedManualMode: true` (a card was handled by hand because the engine doesn't support it) or `downgradeTo: "exploration"` (a takeback, revealed hand, or edited state) keeps the match out of the numbers, as the spec's session modes require.
- **Players** are matched by name and created if new.

The response is `{ created, matchId, sessionId, counts }`. A malformed record gets `400` with a list of `problems`.

With `TEAM_PASSWORD` set, send `Authorization: Bearer <password>`.

## Writing an adapter

Implement `EngineAdapter` in `shared/engine.ts`: a `toGameRecord(nativeLog)` function, and optionally `replayUrl(recordId)`. For phase-rs this likely runs in its game server or client at game end. For XMage it would read the server's game log. Which hook to use is a question for the bake-off thread, which is measuring both engines.

## Simulated results

Simulations don't use `/api/ingest/match`. The simulator's report goes to `POST /api/ingest/sim` (see [`shared/sim.ts`](../shared/sim.ts) and `sim/README.md`). Studies are stored in their own collection, keyed by the simulator's study id, and shown on the Matchups page under "Simulated". They never become matches and never enter the human grid. Deck lists are matched to registered versions by hash; an unknown list is registered as a gauntlet deck under its file name.
