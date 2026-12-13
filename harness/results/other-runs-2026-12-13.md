# Other bake-off runs, 2026-12-13

Machine: 4 cores (Intel Xeon @ 2.10GHz), 15 GB RAM, cloud container.

## Coverage of 5,473 Standard names (harness/coverage/coverage.py)

Antikythera 5,473 (100%), SA-engine 5,473 (100%), Forge 5,473 (100%), XMage 5,395 (98.6%).
gorge: 5,473 of 5,473 have every primitive implemented (bakeoff_cov_test.go).
SA-engine loadcheck on the same names: 5,473 compile, 0 load failures.

XMage missing by set: TRK 63 of 311, HOB 9 of 193, FRA 4 of 285, MSH 1 of 281, TLA 1 (Secret of Bloodbending); SOS complete. Total 78.
Limited deck limited-trk-wu: XMage lacks 5 of its 23 nonland cards.

## SA-engine provenance (harness/provenance/compare_scripts.py vs Forge master)

Lines that restate public card data (Oracle text, name, cost, types, P/T, loyalty, plain keywords) are ignored, and the card's name is normalized. 33,069 scripts with the same file name compared; 31,289 have scripted lines left.
- 1,724 (5.5%) have scripting identical to Forge's script for the same card
- 22.3% of scripted lines appear verbatim in Forge's script for the same card
- scripted lines longer than 60 characters: 15.3% verbatim
- by line kind: SVar 25.2%, A (abilities) 23.4%, S (statics) 23.5%, R (replacements) 14.6%, T (triggers) 10.2%

An earlier version of the script ignored only Oracle lines and reported 3,110 identical scripts; about 1,500 of those were vanilla or keyword-only cards with nothing scripted.

## Determinism and replay

- Antikythera: 500 games (Azorius A vs Jund, seed 100) recorded with 4 threads and with 1 thread: all 500 record files byte-identical. `aky replay` reproduced the recorded winner for 100 of 100 records.
- SA-engine: two runs of 100 games, same seeds: identical event-stream hash.
- gorge: `mtgsim -verify` replayed every game and matched its hash chain (5 of 5 checked; the verify flag runs on every game).
- Forge: two `sim -s 42 -n 10` runs: game logs identical once timestamps and durations are removed.
- XMage: not run. Its shuffles use one process-wide java.util.Random; its server stores match-level results (result.proto: wins per player) and, if enabled, serialized game snapshots for replay.

## Rules pilot (harness/scenarios/pilot.scn) on Antikythera

First run of 25: 21 passed, 4 failed. All 4 were errors in the scenarios: two wrong expectations of mine (Blood Moon and Urza's Saga under the 2023 version of CR 714.4; Opalescence affects only other enchantments) and two syntax mistakes. After fixing those, and adding 10 more: 35 of 35 pass.
Antikythera's own suite: 26,779 passed, 0 failed, 1 skipped (5.7 s).

## Robustness

8,000 random-agent games on the four Standard decks in Antikythera: 0 panics, 0 unfinished.
SA-engine: 600 random games across the three matchups, 0 panics, 1 engine error, in Azorius A vs Jund (seed 57): the engine offered an automatic mana payment that would cost lethal life, then refused it on submit. That is a mismatch between `legal_actions` and `submit`, not a rules bug.
gorge: 900 heuristic-bot games, all finished.
