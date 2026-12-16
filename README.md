# mtg-hillengine

Tools for a Magic team's competitive testing: a team workspace, a game table to play matches in the browser, and a simulator.

Live: https://mtg-hillengine-production.up.railway.app (sign-in required).

## What's here

- [`workspace/`](workspace/): Clayton's Wizards' Workshop, the team workspace app. Decks (versions, sideboard guides, Hands tab for mulligan practice, Stats tab for curve and mana sources), Metagame, Matches, Matchups (played and simulated), Questions, Review (teammates answer "what would you do here" from recorded games), and Events. Play starts a game on the table. See [workspace/README.md](workspace/README.md).
- [`engine/phase/`](engine/phase/): our fork of the [Phase](https://github.com/phase-rs/phase) rules engine. It runs the game table (the team table is in `client/src/components/teamtable/`), the game server that sends finished matches and decision logs to the workspace, and the bot. Notes: [docs/phase-card-support.md](docs/phase-card-support.md), [docs/phase-matchup-tests.md](docs/phase-matchup-tests.md), [docs/decision-logs.md](docs/decision-logs.md), [docs/hand-reading.md](docs/hand-reading.md).
- [`engine/antikythera/`](engine/antikythera/): our fork of the Antikythera rules engine, used only for simulation, with best-of-three matches, sideboarding and replay checkpoints added. See [docs/engine-fork.md](docs/engine-fork.md).
- [`sim/`](sim/): hillsim, simulated matchups on the Antikythera fork. Results show in the workspace under Matchups, Simulated. See [sim/README.md](sim/README.md).
- [`harness/`](harness/): the engine bake-off harness, test decks and card trust files. Findings: [docs/bakeoff-findings.md](docs/bakeoff-findings.md).
- [`deploy/phase/`](deploy/phase/): the Phase server and web client images and their Railway setup.
- [`docs/`](docs/): the original spec ([spec.md](docs/spec.md)), format identity, and card support reports.

## Deploy

Everything runs on Railway: the workspace (built from `workspace/` on merges that change it) and two Phase services, `phase-server` and `phase-web`, pulled from images that GitHub Actions builds when `engine/phase/` or `deploy/phase/` changes. Setup and variables: [deploy/phase/README.md](deploy/phase/README.md) and [workspace/README.md](workspace/README.md).

## CI

GitHub Actions in [`.github/workflows/`](.github/workflows/): workspace checks, Phase client checks, Phase engine tests, Phase table E2E (two seats against a real game server), card report check, simulator checks, deploy checks, and the Phase image build.
