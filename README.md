# mtg-hillengine

Tools for a Magic team's competitive testing.

- [`workspace/`](workspace/): Clayton's Wizards' Workshop (the team workspace app). Decklists, sessions, matchups, sideboard guides, questions, and event packets, with an adapter boundary for the rules engine.
- [`engine/antikythera/`](engine/antikythera/): our fork of the Antikythera rules engine, used for simulation, with best-of-three matches, sideboarding and replay checkpoints added. See [docs/engine-fork.md](docs/engine-fork.md).
- [`harness/`](harness/): the engine bake-off harness and results.
- [`sim/`](sim/): hillsim, simulated matchups on the Antikythera engine. Results show in the workspace under Matchups, Simulated.
