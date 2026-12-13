#!/usr/bin/env bash
# Phase headless speed and determinism on the harness decks.
# Usage: run_phase_speed.sh PHASE_CHECKOUT OUTFILE
# Needs: cargo build --profile server-release -p phase-ai --example bakeoff
# (after copying harness/phase/bakeoff.rs to crates/phase-ai/examples/).
set -euo pipefail
P=$(realpath "$1"); OUT=$(realpath -m "$2")
H=$(cd "$(dirname "$0")/.." && pwd)
D=$H/decks
B=$P/target/server-release/examples/bakeoff
cd "$P"
{
echo "# Phase $(git -C "$P" describe --tags --always) headless, one thread per run, $(nproc) cores, $(date -u +%F)"
echo "# random = uniform pick from engine legal_actions; ai = phase_ai run_ai_actions_headless"
$B client/public $D/azorius-momo-a.txt $D/jund-sacrifice.txt --mode random --games 1 --seed 1 --clone-bench 2>&1 | grep -E "clone|legal_actions"
for pair in "azorius-momo-a jund-sacrifice" "azorius-momo-a mono-green-landfall" "jund-sacrifice mono-green-landfall"; do
  set -- $pair
  echo; echo "## $1 vs $2"
  $B client/public $D/$1.txt $D/$2.txt --mode random --games 100 --seed 1 2>&1 | grep -v "card db"
  $B client/public $D/$1.txt $D/$2.txt --mode ai --difficulty VeryEasy --games 20 --seed 1 2>&1 | grep -v "card db"
done
echo; echo "## determinism: same seed twice (azorius-momo-a vs jund-sacrifice)"
for m in "random" "ai --difficulty Medium"; do
  a=$($B client/public $D/azorius-momo-a.txt $D/jund-sacrifice.txt --mode $m --games 10 --seed 7 2>/dev/null | grep "run hash")
  b=$($B client/public $D/azorius-momo-a.txt $D/jund-sacrifice.txt --mode $m --games 10 --seed 7 2>/dev/null | grep "run hash")
  echo "$m: $a / $b $([ "$a" = "$b" ] && echo SAME || echo DIFFERENT)"
done
} | tee "$OUT"
