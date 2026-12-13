# Engine bake-off harness

Scripts and inputs used to measure candidate engines against the criteria in
`docs/spec.md` ("The bake-off"). Findings and the recommendation are in
`docs/bakeoff-findings.md`. Nothing here vendors engine code: each script runs
against a separate checkout of the engine.

## Layout

| Path | What it is |
|---|---|
| `data/standard-names-2026-12-01.txt` | The 5,473 Standard-legal and banned card names in the Scryfall snapshot of 2026-12-01 |
| `decks/` | Test decks: Azorius Momo in two versions (A, B), Jund Sacrifice, Mono-Green Landfall, and a 40-card Star Trek Limited deck. Built from MTGGoldfish archetype averages; not real players' lists |
| `coverage/coverage.py` | Which names in a list each engine has a card definition for |
| `provenance/compare_scripts.py` | Compares two trees of Forge-syntax card scripts, to test a clean-room claim |
| `scenarios/pilot.scn` | 35 hand-written rules scenarios, in Antikythera's scenario language |
| `scenarios/standard/` | 338 rules scenarios covering every card in the top 16 Standard decks (see `docs/standard-card-check.md`) |
| `decks/meta-2026-12-13/` | The 16 MTGGoldfish Standard archetype lists the card check used |
| `card-trust/standard.tsv` | Per-card trust status for those decks; rebuilt by `card-trust/build.py` |
| `patches/` | Antikythera fixes found by the card check, as `git format-patch` files against upstream ee7b1e9a0 (already applied to `engine/antikythera`) |
| `sa-engine/bakeoff.rs` | Random-play driver for SA-engine on our decks, with an event-stream hash for determinism checks |
| `gorge/bakeoff_cov_test.go` | gorge coverage check for a name list, using the same predicate as its `make report` |
| `bench/run_speed.sh` | One-core throughput on the bake-off decks for Antikythera, SA-engine, gorge and Forge |
| `bench/deck_convert.py` | Converts a deck file to gorge JSON and Forge `.dck` |
| `results/` | Raw output of the runs reported in the findings |

## Running

Check the engines out side by side, for example under `~/eng`:

```
git clone https://github.com/Epistemic-Technology/Antikythera
git clone https://github.com/smallchao/SA-engine
git clone https://github.com/adams-shaun/gorge
git clone --depth 1 https://github.com/Card-Forge/forge
git clone --depth 1 https://github.com/magefree/mage
```

Build:

- Antikythera: `cargo build --release -p antikythera-cli`
- SA-engine: copy `sa-engine/bakeoff.rs` into `crates/mtg-engine/examples/`, then `cargo build --release --example bakeoff --example loadcheck`
- gorge: `GOTOOLCHAIN=auto make build fetch-cards compile-cards` (needs Go 1.25.8; `GOTOOLCHAIN=auto` downloads it)
- Forge: `mvn -B -pl forge-gui-desktop -am package -DskipTests`

Then:

```
python3 -I harness/coverage/coverage.py harness/data/standard-names-2026-12-01.txt ~/eng
python3 -I harness/provenance/compare_scripts.py ~/eng/SA-engine/cards/cardsfolder ~/eng/forge/forge-gui/res/cardsfolder
~/eng/Antikythera/target/release/aky scenario harness/scenarios/pilot.scn
S=$PWD/harness/scenarios/standard; (cd ~/eng/Antikythera && ./target/release/aky scenario $S/*.scn)
python3 harness/card-trust/build.py
ENG=~/eng harness/bench/run_speed.sh
cp harness/gorge/bakeoff_cov_test.go ~/eng/gorge/cmd/forgec/ && NAMES="$PWD/harness/data/standard-names-2026-12-01.txt" && (cd ~/eng/gorge && NAMES="$NAMES" go test ./cmd/forgec -run TestBakeoffCoverage -v)
```

To apply the patches to an Antikythera checkout: `git am harness/patches/*.patch`
(to the vendored copy: `git am --directory=engine/antikythera harness/patches/*.patch`).

Antikythera's own scenario suite: `aky scenario` with no arguments. Its deck
check, which also covers Limited: `aky deck-check DECK --format standard --playable`.

## Not covered yet

- Phase (phase-rs/phase): its card database is built from MTGJSON, which the
  first bake-off session could not reach. Phase gets its own pass.
- XMage as a server for team play: needs teammates at real clients.
- Porting `pilot.scn` to the other engines' scenario formats.
- Determinism across two different machines. Runs here repeat on one machine
  and across thread counts.
