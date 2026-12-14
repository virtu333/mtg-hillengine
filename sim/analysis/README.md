# Deck-choice analysis

Python 3 with numpy. Inputs are plain files in the repo; nothing is fetched.

- `common.py`: deck names, the MTGGoldfish-to-MTGDecks archetype mapping, loaders for the outside matrix (`sim/data/`), MTGGoldfish shares (deck file headers) and hillsim reports.
- `compare.py OUTSIDE SIM_REPORT DECKDIR [MIN_N]`: simulator matrix against the outside matrix, overall, by deck class and per deck.
- `pick.py OUTSIDE DECKDIR`: weighted pick for the St. Louis candidates with ranges (beta cells, field draws, level-1 shifts, Swiss play-out). Env: `OTHER_NEUTRAL=1` treats the unlisted part of the field as even; `SEL_ROW` picks the MTGDecks row for Selesnya Michelangelo; `EXTRA_CANDIDATES=a,b` adds deck files to the candidate list.
- `calibrate.py OUTSIDE SIM_REPORT [--set dev|held|all] [--cells]`: the calibration check for a pilot, on development or held-out cells (see `sim/README.md`, Calibration). `--cells` lists every cell, worst first; don't use it on the held-out set while tuning.
- `versus.py X Y DECK DECK... [--pairs N] [--all]`: two pilots head to head on the same seeds with the pilots swapped between decks. It runs `sim/target/release/hillsim`, so build first and don't rebuild while it runs.
- `export_workspace.py OUTSIDE PICKDIR DEST`: outside matrix plus pick as a workspace outside report (Matchups, "Outside data").

`sim/data/mtgdecks-*.txt` is transcribed from mtgdecks.net/Standard/winrates (it loads only in a browser): row deck's rounded match win % and match count per column.

Results and write-up: `sim/results/2026-12-14-stlouis.md`.
