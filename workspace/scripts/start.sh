#!/bin/sh
# Container start: refresh the card database when it is missing or older than 7 days, then run the server.
# A failed download does not block startup; the server keeps the last good cards.json.
set -u
DATA_DIR="${DATA_DIR:-/data}"
mkdir -p "$DATA_DIR"
CARDS="$DATA_DIR/cards.json"
if [ ! -s "$CARDS" ] || [ -n "$(find "$CARDS" -mtime +7 2>/dev/null)" ]; then
  echo "Syncing cards from Scryfall"
  node_modules/.bin/tsx scripts/sync-cards.ts || echo "Card sync failed; starting with the existing card file, if any"
fi
exec node_modules/.bin/tsx server/index.ts
