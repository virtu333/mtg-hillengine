"""Phase coverage of a name list, a set, and deck files, from Phase's
client/public/coverage-data.json (written by scripts/gen-card-data.sh).

usage: python3 -I coverage.py PHASE_CHECKOUT NAMES_FILE SET_CODE [DECK ...]
A card counts as supported when Phase marks it supported (no parse gaps).
Phase lists each face of a multi-face card separately, so a "A // B" card is
supported only if every face is, and has no definition if any face is missing.
A deck line that names only the front face is matched to the full name."""
import json, sys, collections

phase, names_file, set_code, *decks = sys.argv[1:]
d = json.load(open(f"{phase}/client/public/coverage-data.json"))
sup = {}
for c in d["cards"]:
    n = c["card_name"].lower()
    sup[n] = sup.get(n, False) or c["supported"]

names = [l.strip() for l in open(names_file) if l.strip() and not l.startswith("#")]
full_by_front = {n.lower().split(" // ")[0]: n.lower() for n in names if " // " in n}

def look(name):
    n = name.lower()
    if n in sup and " // " not in n: return sup[n]
    n = full_by_front.get(n, n)
    faces = n.split(" // ")
    if len(faces) > 1 and n in sup and not any(f in sup for f in faces):
        return sup[n]
    vals = [sup.get(f) for f in faces]
    if any(v is None for v in vals): return None
    return all(vals)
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
        head = line.lower().rstrip(":")
        if head in ("deck", "main", "maindeck", "sideboard"):
            side = head == "sideboard"; continue
        k, name = line.split(" ", 1)
        k = int(k.rstrip("xX")); tot += k
        st = look(name)
        if st: ok += k
        else: bad.append(f"{k} {name}{' (SB)' if side else ''}{' [no definition]' if st is None else ''}")
    print(f"{deck.split('/')[-1]}: {ok}/{tot} cards supported (main+side); not: {', '.join(bad) or 'none'}")
