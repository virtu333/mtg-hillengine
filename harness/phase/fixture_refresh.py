#!/usr/bin/env python3
"""Add or refresh entries in Phase's integration card fixture for named test files.

Usage (from the repo root, after ./scripts/gen-card-data.sh in engine/phase):
  python3 -I harness/phase/fixture_refresh.py [--stale] [--dry-run] TEST_FILE...

Phase's own scripts/gen-test-fixture.py rewrites every fixture entry from the
local export, which also restamps thousands of unrelated cards with this
export's metadata. This helper touches only the cards the given test files
name: every double-quoted string literal that is a card key in
engine/phase/client/public/card-data.json, plus faces that share a
scryfall_oracle_id with one of them. Missing cards are added; a card already
in the fixture is replaced only when its rules fields (everything but printing
metadata) differ from the export. All other entries keep their bytes. The output is written
in the canonical shard format (engine/phase/scripts/lib/fixture_shards.py).

--stale applies the same rules-field check to every fixture entry, so all
tests run against what the current parser produces.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
PHASE = ROOT / "engine" / "phase"
EXPORT = PHASE / "client" / "public" / "card-data.json"
FIXTURE_DIR = PHASE / "crates" / "engine" / "tests" / "fixtures" / "integration_cards"
STRING_LITERAL = re.compile(r'"((?:[^"\\]|\\.)*)"')
# Printing metadata, not rules: left alone by --stale.
METADATA = {"metadata", "rarities", "printings", "legalities", "rulings", "brawl_commander",
            "is_commander", "is_oathbreaker", "bracket_signals"}

sys.path.insert(0, str(PHASE / "scripts" / "lib"))
import fixture_shards  # noqa: E402


def referenced_keys(paths, export):
    """Same scan as gen-test-fixture.py: line by line, unescape, lowercase."""
    keys = set()
    for path in paths:
        for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
            for raw in STRING_LITERAL.findall(line):
                key = raw.replace('\\"', '"').replace("\\\\", "\\").lower()
                if key in export:
                    keys.add(key)
    return keys


def main(argv):
    dry_run = "--dry-run" in argv
    stale = "--stale" in argv
    paths = [pathlib.Path(a) for a in argv if a not in ("--dry-run", "--stale")]
    if not paths and not stale:
        sys.exit(__doc__)
    export = json.loads(EXPORT.read_text(encoding="utf-8"))
    by_oracle = {}
    for key, value in export.items():
        oid = value.get("scryfall_oracle_id") if isinstance(value, dict) else None
        if oid:
            by_oracle.setdefault(oid, []).append(key)
    named = referenced_keys(paths, export)
    selected = set(named)
    for key in named:
        oid = export[key].get("scryfall_oracle_id")
        if oid:
            selected.update(by_oracle.get(oid, ()))

    current = fixture_shards.parse_shards(fixture_shards.read_shards(FIXTURE_DIR))

    def rules_differ(key):
        old, fresh = current[key], export[key]
        return any(old.get(f) != fresh.get(f) for f in (set(old) | set(fresh)) - METADATA)

    added = sorted(k for k in selected if k not in current)
    candidates = (selected | set(current)) if stale else selected
    changed = sorted(k for k in candidates if k in current and k in export and rules_differ(k))
    for key in added + changed:
        current[key] = export[key]
    print(f"{len(named)} cards named ({len(selected)} with sibling faces): "
          f"{len(added)} added, {len(changed)} refreshed")
    for key in added:
        print(f"  + {key}")
    for key in changed:
        print(f"  ~ {key}")
    if not dry_run:
        fixture_shards.write_shards(FIXTURE_DIR, fixture_shards.render_shards(current))


if __name__ == "__main__":
    main(sys.argv[1:])
