# Seam fixtures

Files both sides of a seam test against, so neither can change shape without the other noticing.

- `guides.json`: the workspace's guide export (`GET /api/sim/guides`, `npm run sim:guides`) for a small deck and guide. Written by `workspace/test/seam.test.ts`; `sim/src/seam.rs` loads it and checks the plans hillsim makes from it.
- `report.json`: a hillsim best-of-three report with sideboard notes. Written by `sim/src/seam.rs` (only its shape is compared, since values move with any simulator change); `workspace/test/seam.test.ts` ingests it and checks the notes reach the Simulated grid.
- `card-names.tsv`: pairs of card names and whether each implementation treats them as the same card (workspace `cardKey`, sim `board::norm_card` and `trust::key`, harness `fold`). It records today's behaviour, differences included, so unifying them is a deliberate change. `check_names.py` checks the harness column.

- `positions/recorded-game.jsonl`: the positions Phase exports from a recorded game (`phase-decisions --positions`, `docs/decision-logs.md`), from a scripted test game with made-up players. Written by the server-core test `a_recorded_game_exports_positions_for_the_simulator`, which also checks that every key in it is one the exporter still writes; `sim/src/real.rs` imports it and checks that the simulator replays the positions as played.

After a deliberate change, regenerate with `UPDATE_SEAM=1 npm test -- seam` (workspace), `UPDATE_SEAM=1 cargo test --release seam` (sim) or `UPDATE_SEAM=1 cargo test -p server-core a_recorded_game_exports_positions` (Phase, in `engine/phase`), then run the other side's tests. CI runs them (workspace-checks.yml, sim-checks.yml, phase-engine-tests.yml); a change to a fixture alone runs the workspace and simulator checks, not Phase's.
