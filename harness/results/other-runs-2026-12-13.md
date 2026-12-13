# Other bake-off runs, 2026-12-13

Machine: 4 cores (Intel Xeon @ 2.10GHz), 15 GB RAM, cloud container.

## Coverage of 5,473 Standard names (harness/coverage/coverage.py)

Antikythera 5,473 (100%), SA-engine 5,473 (100%), Forge 5,473 (100%), XMage 5,395 (98.6%).
gorge: 5,473 of 5,473 have every primitive implemented (bakeoff_cov_test.go).
SA-engine loadcheck on the same names: 5,473 compile, 0 load failures.

XMage by set: TRK 248/311, FRA 281/285, HOB 184/193, MSH 280/281, SOS 271/271.
Limited deck limited-trk-wu: XMage lacks 5 of its 23 nonland cards.

## SA-engine provenance (harness/provenance/compare_scripts.py vs Forge master)

33,069 scripts with the same file name compared, Oracle lines ignored, card name normalized:
- 3,110 (9.4%) identical to Forge's script
- 67.5% of non-Oracle lines appear verbatim in Forge's script for the same card
- by line kind: A (abilities) 23.4%, T (triggers) 10.2%, S (statics) 23.5%, R (replacements) 14.6%, SVar 25.2%
- ability, trigger, static, replacement and SVar lines longer than 60 characters: 15.3% verbatim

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
SA-engine: 1 engine error in 600 random games (Azorius A vs Jund), 0 panics.
gorge: 900 heuristic-bot games, all finished.
