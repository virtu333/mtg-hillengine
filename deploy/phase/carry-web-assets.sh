#!/bin/sh
# Picks the files a new phase-web image carries over from the live one, so a
# browser still running an earlier build (from its service worker) can fetch
# that build's hashed files: engine WASM, JS chunks, card-data-<hash>.json.
#
#   carry-web-assets.sh <previous /usr/share/nginx> <new build's file list> <out>
#
# Each image keeps the file lists of its own build and the build before it
# (<nginx>/builds/1.txt, 2.txt). The new image serves its own build plus those
# two, so a browser up to two deploys behind can still start, and nothing older
# piles up. <out>/html gets the carried files and <out>/builds the lists.
set -eu
mkdir -p "$3/html" "$3/builds"
prev=$(cd "$1" && pwd) own=$2 out=$(cd "$3" && pwd)
cp "$own" "$out/builds/1.txt"

if [ -f "$prev/builds/1.txt" ]; then
  cp "$prev/builds/1.txt" "$out/builds/2.txt"
  [ ! -f "$prev/builds/2.txt" ] || cp "$prev/builds/2.txt" "$out/builds/3.txt"
elif [ -f "$prev/build-files.txt" ]; then
  # Image from before the builds/ lists: one list, its own build.
  cp "$prev/build-files.txt" "$out/builds/2.txt"
elif [ -d "$prev/html/assets" ]; then
  # Image with no list at all: treat everything it serves as one build.
  (cd "$prev/html" && { find assets -type f; find . -maxdepth 1 -type f -name 'card-data-*.json*' | sed 's#^\./##'; }) > "$out/builds/2.txt"
fi
# (A fresh, local or fork build has no previous image and carries nothing.)

cat "$out/builds/2.txt" "$out/builds/3.txt" 2>/dev/null | sort -u | while read -r f; do
  [ ! -f "$prev/html/$f" ] || echo "$f"
done > "$out/keep.txt"
if [ -s "$out/keep.txt" ]; then
  (cd "$prev/html" && tar -cf - -T "$out/keep.txt") | tar -xpf - -C "$out/html"
fi
echo "carried from the live image: $(wc -l < "$out/keep.txt") files"
rm "$out/keep.txt"
