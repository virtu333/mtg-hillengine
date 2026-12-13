#!/usr/bin/env bash
# One-core throughput on the bake-off decks, for each engine that runs headless.
# Usage: ENG=/path/to/engine/checkouts harness/bench/run_speed.sh > results.txt
# Expects: $ENG/Antikythera (release build), $ENG/SA-engine (bakeoff example
# built), $ENG/gorge (make build; fetch-cards; compile-cards),
# $ENG/forge (forge-gui-desktop jar built). Run with nothing else on the box.
set -u
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ENG="${ENG:-$HOME/eng}"
TMP="$(mktemp -d)"
PAIRS="azorius-momo-a:jund-sacrifice azorius-momo-a:mono-green-landfall jund-sacrifice:mono-green-landfall"

# Main decks as plain "<n> <name>" lines, and gorge / Forge formats.
mkdir -p "$TMP/main" "$TMP/gorge" "$TMP/forge"
for f in "$HERE"/decks/*.txt; do
  b=$(basename "$f" .txt)
  awk '/^Sideboard/{exit} /^[0-9]/' "$f" > "$TMP/main/$b.txt"
  python3 -I "$HERE/bench/deck_convert.py" "$f" "$TMP/gorge/$b.json" "$TMP/forge/$b.dck"
done

# t OUT CMD...: run CMD with stdout+stderr to OUT, print wall seconds.
t() { local out=$1 s e; shift; s=$(date +%s.%N); "$@" > "$out" 2>&1; e=$(date +%s.%N); echo "wall_seconds $(echo "$e - $s" | bc)"; }

echo "# machine: $(nproc) cores, $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2)"
for p in $PAIRS; do
  a=${p%%:*}; b=${p##*:}
  echo "## $a vs $b"
  echo "### antikythera random, 1 thread, 2000 games"
  RAYON_NUM_THREADS=1 "$ENG/Antikythera/target/release/aky" sim --deck1 "file:$TMP/main/$a.txt" --deck2 "file:$TMP/main/$b.txt" --games 2000 --seed 1 | tail -3
  echo "### antikythera greedy, 1 thread, 300 games"
  RAYON_NUM_THREADS=1 "$ENG/Antikythera/target/release/aky" sim --deck1 "file:$TMP/main/$a.txt" --deck2 "file:$TMP/main/$b.txt" --games 300 --seed 1 --agent1 greedy --agent2 greedy | tail -3
  echo "### sa-engine random, 1 thread, 200 games"
  NO_HASH=1 "$ENG/SA-engine/target/release/examples/bakeoff" "$ENG/SA-engine/cards/cardsfolder" "$TMP/main/$a.txt" "$TMP/main/$b.txt" 200 1 | grep -v -e card-index -e "event-stream hash"
  echo "### gorge heuristic bot, 1 process, 300 games"
  (cd "$ENG/gorge" && t "$TMP/g.txt" ./bin/mtgsim -dir .cards -deckdir "$TMP/gorge" -decks "$a,$b" -seats 2 -games 300 -seed 1; grep -o 'winner=[^,]*' "$TMP/g.txt" | sort | uniq -c)
  echo "### forge AI, 20 games"
  (cd "$ENG/forge/forge-gui" && t "$TMP/f.txt" java -Xmx4g -Djava.awt.headless=true -jar ../forge-gui-desktop/target/forge-gui-desktop-*-jar-with-dependencies.jar sim -d "$a.dck" "$b.dck" -D "$TMP/forge" -n 20 -s 1 -q; grep "Match Result" "$TMP/f.txt" | tail -1)
done
rm -rf "$TMP"
