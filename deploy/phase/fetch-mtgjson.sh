#!/usr/bin/env bash
# Downloads the MTGJSON inputs that engine/phase/scripts/gen-card-data.sh reads,
# into data/mtgjson, the same files that script fetches on a refresh. The image
# build runs this in its own layer, keyed by the ISO week (MTGJSON_WEEK), so the
# inputs are fetched once a week instead of on every build, matching the
# script's own weekly refresh. gen-card-data.sh then runs with
# MTGJSON_SKIP_REFRESH=1 and uses these files.
set -euo pipefail
cd /src
# shellcheck source=/dev/null
source scripts/lib/mtgjson-fetch.sh

DIR=data/mtgjson
mkdir -p "$DIR"
for name in AtomicCards.json Meta.json CardTypes.json SetList.json; do
  echo "Downloading MTGJSON $name..."
  mtgjson_download "$name" "$DIR/$name"
done
./scripts/fetch-token-sets.sh
echo "Downloading MTGJSON AllDeckFiles..."
mkdir -p "$DIR/decks"
"${MTGJSON_CURL[@]}" -o "$DIR/AllDeckFiles.tar.gz" "$MTGJSON_BASE/AllDeckFiles.tar.gz"
tar -xzf "$DIR/AllDeckFiles.tar.gz" -C "$DIR/decks" --strip-components=1
rm -f "$DIR/AllDeckFiles.tar.gz"
date -u +%Y-W%V > "$DIR/.refresh-week"
du -sh "$DIR"
