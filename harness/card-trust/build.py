#!/usr/bin/env python3
"""Build harness/card-trust/standard.tsv from the deck lists, the Standard
scenarios, and the two result files (upstream and fork).

Usage: python3 harness/card-trust/build.py   (from the repo root)

Statuses:
  verified       a scenario named after the card passes on upstream and the fork
  tested         the card only appears as a supporting card in passing scenarios
  fixed-in-fork  fails on upstream, passes with harness/patches applied
  known-bug      engine bug, not fixed; the note gives the workaround
  failing        a scenario named after the card fails on upstream or the fork
  untested       no scenario uses the card
fixed-in-fork and known-bug come only from OVERRIDES below.
A "disputed:" note marks a ruling to put to the judge.
"""
import json, re, pathlib, collections

ROOT = pathlib.Path(__file__).resolve().parents[2]
H = ROOT / "harness"
BASICS = {"Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes"}

OVERRIDES = {
    "Springleaf Drum": ("fixed-in-fork", "upstream payment ignored 'tap an untapped creature' mana; patch 0002"),
    "Gene Pollinator": ("fixed-in-fork", "upstream payment ignored 'tap an untapped permanent' mana; patch 0002"),
    "Kaito, Bane of Nightmares": ("fixed-in-fork", "upstream kept him a planeswalker on his turn, so combat damage removed loyalty; patch 0001; also kept hexproof under a later Tishana's Tidebinder (judge ruled it loses it, I35b), patch 0003; ninjutsu beside another Kaito crashed at the legend rule, patch 0007"),
    "Great Hall of the Biblioplex": ("fixed-in-fork", "upstream payment skipped its restricted any-color ability (activate by hand); patch 0005"),
    "Tablet of Discovery": ("fixed-in-fork", "upstream payment skipped its RR ability (instants and sorceries only; activate by hand); patch 0005; a milled card with flashback (Think Twice) was offered for its mana cost and cast with flashback, patch 0007"),
}

# Short names used in scenario titles when the first comma part isn't.
ALIASES = {
    "Amalia Benavides Aguirre": "Amalia",
    "Captain James T. Kirk": "Captain Kirk",
    "Smaug the Magnificent": "Smaug",
    "The Theorist, Jace Beleren": "The Theorist",
}

def decks():
    out = collections.defaultdict(list)
    for f in sorted((H / "decks/meta-2026-12-13").glob("*.txt")):
        for line in f.read_text().splitlines():
            m = re.match(r"\s*(\d+)\s+(.+?)\s*$", line)
            if m and not line.lstrip().startswith("#"):
                name = m.group(2)
                if name not in BASICS and f.stem not in out[name]:
                    out[name].append(f.stem)
    return out

def scenarios():
    res = []
    for f in sorted((H / "scenarios/standard").glob("*.scn")) + [H / "scenarios/pilot.scn"]:
        for m in re.finditer(r'scenario "([^"]+)" \{(.*?)\n\}', f.read_text(), re.S):
            title, body = m.groups()
            res.append((title, title.split()[0], body))
    return res

def results(path):
    st = {}
    for line in path.read_text().splitlines():
        m = re.match(r'(ok|FAIL|skip)\s+\S+ "([^"]+)"', line)
        if m:
            st[m.group(2)] = m.group(1)
    return st

def main():
    up = results(H / "results/standard-scenarios-upstream-ee7b1e9a0.txt")
    fork = results(H / "results/standard-scenarios-fork.txt")
    counts = json.loads((H / "card-trust/upstream-scenario-counts.json").read_text())
    scns = scenarios()
    rows = []
    for name, dl in sorted(decks().items()):
        short = ALIASES.get(name, name.split(",")[0])
        pat = re.compile(r"(?<![\w'])" + re.escape(short) + r"(?![\w])")
        named = [s for s in scns if pat.search(s[0].split(" ", 1)[1])]
        used = [s for s in scns if f'"{name}"' in s[2] and s not in named]
        ids = [s[1] for s in named] or [s[1] for s in used]
        if name in OVERRIDES:
            status, note = OVERRIDES[name]
        elif not named and not used:
            status, note = "untested", ""
        else:
            # Failures only count against the card a scenario is named after.
            bad = [s[1] for s in named if fork.get(s[0]) == "FAIL" or up.get(s[0]) == "FAIL"]
            if bad:
                status, note = "failing", "fails: " + " ".join(bad)
            else:
                ran = [s for s in named if fork.get(s[0]) == "ok"]
                status = "verified" if ran else "tested"
                note = "" if ran else f"supporting card in {len(used)} passing scenarios"
        n = counts.get(name, {}).get("upstream_scn", "")
        rows.append((name, status, note, " ".join(ids), str(n), " ".join(dl)))
    out = H / "card-trust/standard.tsv"
    with out.open("w") as f:
        f.write("name\tstatus\tnote\tscenarios\tupstream_scenarios\tdecks\n")
        for r in rows:
            f.write("\t".join(r) + "\n")
    print(collections.Counter(r[1] for r in rows), len(rows))

main()
