# Table end-to-end tests

These drive the real team table in Chromium against a real `phase-server`, with two seats in one game:

- **Ana** is a protocol seat (`harness/seat.ts`): a plain WebSocket client that hosts the game. In sandbox games it sets up boards with the engine's debug actions (set the step, create cards and tokens), so a test reaches the moment it cares about in a few seconds.
- **Ben** is a browser seat (`harness/browser.ts`): the built client in team mode with the new table, joined through `/start?join=CODE` the way a teammate joins. Tests click what a player clicks and read the answer from the engine's state on Ana's side.

`harness/workspace.ts` stands in for the workspace's notes endpoints, with adjustable delays, for the sideboarding notes cases.

Each spec file starts its own server on a free port with a fresh data directory, built from the committed card fixture (`crates/engine/tests/fixtures/integration_cards`).

## Known bugs

A test for a bug that isn't fixed yet calls `knownBug("...")` at its top. Playwright then expects it to fail, so the suite stays green while the bug is open, and goes red with "expected to fail, but passed" when the fix lands. That is the signal to delete the `knownBug` line in the fixing PR. Run with `E2E_SHOW_KNOWN=1` to see the real failures.

## Running locally

```sh
# from engine/phase
./scripts/build-wasm.sh wasm-dev
cd client && pnpm exec vite build && cd ..
CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false cargo build -p phase-server

cd client
pnpm exec playwright test -c playwright.team.config.ts            # all
pnpm exec playwright test -c playwright.team.config.ts piles      # one file
E2E_SHOW_KNOWN=1 pnpm exec playwright test -c playwright.team.config.ts -g "Lotus Field"
```

- `PHASE_SERVER_BIN` points at a server binary elsewhere (default: the first of `target-e2e/debug`, `target/debug`, `target/release`).
- `PW_CHROMIUM_PATH` points at a Chromium binary when Playwright's own isn't installed.
- `E2E_NO_WEB=1` skips starting `vite preview`: for protocol-only specs (simultaneous, stale-actions), or when you serve `dist` on port 4180 yourself.
- `FC_SEED` changes the seed of the property tests.
- Build the server with debug assertions off: production runs release, and the engine's debug-only invariant checks stop games that production plays on.
- Decks must be legal in the game's format, and a Bo3 deck needs a sideboard. Games are Standard unless the test passes `format: "Modern"`, which also turns on loop shortcuts as the start page does. Sandbox games can create any card, legal or not.

## Writing a test

- Test something a player does and sees, through clicks, and check the result in the engine's state.
- A reviewer's reproduction becomes a test here or a `GameScenario` test in the engine, whichever reaches the bug.
- Use a property test (`fast-check`) when the inputs are many: schedules, stale answers, which cards in a pile.
- Avoid fixed sleeps except where a test is about timing (double clicks, settle guards); then say why.
