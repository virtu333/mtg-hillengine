"""Phase coverage of a name list, a set, and deck files, from Phase's
client/public/coverage-data.json (written by scripts/gen-card-data.sh).

usage: python3 -I coverage.py PHASE_CHECKOUT NAMES_FILE SET_CODE [DECK ...]
A card counts as supported when Phase marks it supported (no parse gaps).
Double-faced and split cards are matched on the front name too."""
import json, sys, collections

phase, names_file, set_code, *decks = sys.argv[1:]
d = json.load(open(f"{phase}/client/public/coverage-data.json"))
sup = {}
for c in d["cards"]:
    n = c["card_name"].lower()
    sup[n] = sup.get(n, False) or c["supported"]
    gaps = c
def look(name):
    n = name.lower()
    if n in sup: return sup[n]
    front = n.split(" // ")[0]
    return sup.get(front)

names = [l.strip() for l in open(names_file) if l.strip() and not l.startswith("#")]
res = collections.Counter()
missing, unsupported = [], []
for n in names:
    s = look(n)
    if s is None: res["missing"] += 1; missing.append(n)
    elif s: res["supported"] += 1
    else: res["unsupported"] += 1; unsupported.append(n)
print(f"{names_file}: {len(names)} names; supported {res['supported']} "
      f"({100*res['supported']/len(names):.1f}%), defined-with-gaps {res['unsupported']}, no definition {res['missing']}")
for n in missing[:20]: print("  missing:", n)

s = d["coverage_by_set"].get(set_code.upper())
print(f"set {set_code.upper()}: {s}")

for deck in decks:
    tot = ok = 0; bad = []
    side = False
    for line in open(deck):
        line = line.strip()
        if not line or line.startswith("#"): continue
        if line.lower() in ("deck", "sideboard"):
            side = line.lower() == "sideboard"; continue
        k, name = line.split(" ", 1)
        k = int(k); tot += k
        st = look(name)
        if st: ok += k
        else: bad.append(f"{k} {name}{' (SB)' if side else ''}{' [no definition]' if st is None else ''}")
    print(f"{deck.split('/')[-1]}: {ok}/{tot} cards supported (main+side); not: {', '.join(bad) or 'none'}")
