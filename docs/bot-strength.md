# Measuring the table bot's strength

2026-12-25. How to measure a change to the bot teammates play against
(`engine/phase/crates/phase-ai`), what was measured, and what the numbers say.

## The tool

`ai-ablate` plays one bot label against another on the same decks and seeds.
Each seed and seating is played twice with the labels swapped, so a setting
that changes no decision plays the same game twice and cancels exactly.

```
cd engine/phase
cargo build --profile server-release -p phase-ai --bin ai-ablate
target/server-release/ai-ablate --cards CARD_DATA.json \
  --decks a.txt,b.txt,... \
  --treatment "Medium+read=standard+temp=0.3" --baseline "Medium+read=standard" \
  --seeds 6 --seed 1000 --jobs 4 --out run.jsonl
python3 harness/bot-strength/read.py run.jsonl
```

`--platform wasm` (the default) uses the browser's search budgets in
measurement mode, so results do not depend on machine load. `--logs DIR`
writes readable games with both hands, `--explain` adds the scores behind each
decision, `--stats FILE` records what each policy said.

A label is the table's bot name plus options. `ai-ablate` refuses a label
with an option or value it does not know. Measuring options
(`phase-ai/src/label_overrides.rs`); no table bot carries one:

| option | meaning |
|---|---|
| `off=PolicyA,PolicyB` | skip those tactical policies (`off=all`, every policy, in `ai-ablate` only) |
| `temp=` | how randomly a move is drawn from the scores (preset 1.0) |
| `depth=`, `nodes=`, `branch=`, `rollout=`, `samples=` | search size |
| `clock=off` | leave the damage race out of the evaluation |
| `forced=free` | forced steps inside a move cost no search depth |
| `arch=flat` | every deck type gets the fitted weights, without the hand-set deck-type multipliers |
| `combat=1` | combat lookahead |
| `w.hand=` and other `w.*`, `p.*` | multiply an evaluation weight, set a profile value |

Six meta decks, six seeds: 360 games in about 9 minutes on four cores. One
standard error at 360 games is 1.6 points, at 900 games 1.0 (pairs are
correlated, so the script computes it from pairs).

## What ships with this change

- The tool, the label options and the reader script.
- **The damage race is priced** (`tap_cost::damage_clock_differential`). The
  evaluation counted life the same at 20 and at 1. It now adds the share of a
  life total that the attack standing on the board takes in one turn, squared,
  for each side. Traced decision: 4c Control at 1 life against four creatures
  scored Day of Judgment 39.44, a do-nothing artifact 39.57 and passing 37.12.
  With the race priced the wipe leads 39.44 to 25.57. It reads the battlefield
  only. Two play tests in `phase-ai/tests/scenarios.rs` fail without it.
  Win rate is unchanged within noise (below), and so is thinking time.
  Limits: a power change that lasts until end of turn is read as lasting,
  only Defender is known as "can't attack", and with more than two players
  every opponent's creatures count as blockers (as in the existing attack
  estimate it is built on).

## Results

Against `Medium+read=standard` (the table's "Strongest"), six decks, seeds
from 1000, 360 games unless said. Win rate is the treatment's.

| treatment | win rate | note |
|---|---|---|
| `off=all` (all 82 policies off) | 46.7% of 600 | the policies together are worth about 3 points, nearly all for 4c Control and Jund |
| `temp=0.3` | 54.2% | **did not hold up**, see below |
| `temp=0.1` | 51.7% | |
| `depth=3+nodes=48` | 53.6% | 55 ms a decision against 36; not rerun on fresh seeds |
| `nodes=48` | 50.0% | the node budget is not what limits it |
| `arch=flat` | 52.2% | no deck worse; flips four existing search tests |
| race priced | 50.0% | |
| `arch=flat` + race + `temp=0.3` | 53.1% | |
| `w.hand=0.5` | 50.8% | |
| `combat=1` | 49.6% of 254 | slower |
| three lookahead fixes (free cast steps, settled stack at leaves, lasting effects only) | 49.2% of about 550 | not in this change |

Fresh seeds (from 7000), 900 games, `temp=0.3` with the race priced against
the bot before this change: **50.8% ± 1.0** (pairs +47 −40). By deck: 4c
Control 13% to 17%, Jund 33% to 39%, Dimir 64% to 70%, Prowess 58% to 61%,
Landfall 55% to 51%, Mono-Red 71% to 67%.

The race priced alone, seeds from 9000, 600 games: 50.8% ± 1.0 (pairs +22
−17), 26.3 ms a decision against 27.6.

The final build against itself with `clock=off`, seeds from 11000, 600 games:
49.5% ± 1.0 (pairs +16 −19), 17.7 ms a decision on both sides.

## What the numbers say

1. Nothing measured here is a proven gain. `temp=0.3` was the best of a dozen
   settings tried at 360 games, and the best of a dozen noisy numbers is too
   high. On fresh seeds it is within noise of even. A setting needs about 900
   games on seeds it was not chosen on before it is believed.
2. Less random choice helps the spell decks and hurts where the bot's scores
   are wrong. Found case: Fabled Passage with three Forests and a four-drop in
   hand. The search scores passing 31.13 and cracking 30.35 at every priority,
   because depth runs out on the forced steps (pass to resolve, take the land)
   before the cast. At `temp=1.0` the dice crack it anyway and the four-drop
   is cast in 29 of 40 runs; at `temp=0.3` in 9 of 40.
3. `forced=free` fixes that (cracking scores 35.09) and keeps every play test
   passing, but one line then sees further than its siblings, and six other
   tests flip (three Demonic Consultation lines, a three-player lethal
   target, a search-order check and a community scenario). Not measured in
   games.
4. The bot is weak with spell decks: in mirrored play it wins 6 to 22% with 4c
   Control and 21 to 39% with Jund, against 70 to 79% with Mono-Red.

## Leads, in the order I would take them

1. Even horizons in the search. The pass line's leaf stops in the bot's own
   turn while other lines stop mid-resolution; `forced=free` and the three
   lookahead fixes each repair one case and unbalance another. Fix that first,
   then rerun `temp=0.3`, which should then gain everywhere.
2. Deck-type multipliers (`deck_profile.rs`). They are hand-set on top of the
   fitted weights. 4c Control is classed as combo: a card in hand is worth
   6.25 points and the opponent's four-creature board 8.3. `arch=flat` is the
   switch; fitting them from self-play is the real fix.
3. One step deeper (`depth=3+nodes=48`) at 1.6 times the thinking time, after
   a browser timing check.
4. Mana spent on activations that do nothing (a land ability scored 30.40
   against passing at 30.37).
