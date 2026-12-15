#!/bin/sh
# Container start: refresh the card database when it is missing, older than 7 days, or written by an older
# sync (the schema at the head of the file is not CARD_SCHEMA in shared/cards.ts), then run the server.
# A failed download does not block startup; the server keeps the last good cards.json.
set -u
DATA_DIR="${DATA_DIR:-/data}"
mkdir -p "$DATA_DIR"
CARDS="$DATA_DIR/cards.json"
CARD_SCHEMA=2
if [ ! -s "$CARDS" ] || [ -n "$(find "$CARDS" -mtime +7 2>/dev/null)" ] || ! head -c 40 "$CARDS" | grep -q "\"schema\":$CARD_SCHEMA[,}]"; then
  echo "Syncing cards from Scryfall"
  node_modules/.bin/tsx scripts/sync-cards.ts || echo "Card sync failed; starting with the existing card file, if any"
fi
exec node_modules/.bin/tsx server/index.ts
