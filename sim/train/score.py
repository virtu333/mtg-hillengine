#!/usr/bin/env python3
"""Score pilots against a reference pilot with the decks swapped around.

    score.py --hillsim BIN --decks A.txt B.txt --pilots net:W.bin skilled-fast
             [--reference skilled] [--pairs 500] [--seed 1]

For each pilot and each deck: the pilot with that deck against the
reference pilot with every deck, the same deck included (a mirror, where
an equal pilot wins half). Single games, each seed played from both
seats (`hillsim run --unit game1`). The seeds are `hillsim run`'s, which
training never uses (its seeds have the top bit set).

Prints one line a cell and a JSON list at the end.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import tempfile

LINE = re.compile(r"^(\S+) \((.*?)\) vs (\S+) \((.*?)\): ([\d.]+)% \[([\d.]+)-([\d.]+)\] of (\d+) games.*?([\d.]+) core-s")


def play(hillsim, deck_a, deck_b, pilot_a, pilot_b, pairs, seed, work):
    """Win rate of deck_a's pilot. A mirror plays a copy of the list under another name."""
    a = os.path.join(work, "a", os.path.basename(deck_a))
    b = os.path.join(work, "b", os.path.basename(deck_b))
    if os.path.basename(deck_a) == os.path.basename(deck_b):
        b = b[:-4] + "-mirror.txt"
    for src, dst in ((deck_a, a), (deck_b, b)):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copy(src, dst)
    name = lambda p: os.path.basename(p)[:-4]
    cmd = [hillsim, "run", a, b, "--unit", "game1", "--pairs", str(pairs), "--seed", str(seed), "--controls", "0", "--replay-pairs", "0", "--pilot-for", f"{name(a)}={pilot_a}", "--pilot-for", f"{name(b)}={pilot_b}", "--out", os.path.join(work, "report.json")]
    out = subprocess.run(cmd, check=True, capture_output=True, text=True).stdout
    for line in out.splitlines():
        m = LINE.match(line)
        if m:
            return dict(rate=float(m[5]), low=float(m[6]), high=float(m[7]), games=int(m[8]), core_s=float(m[9]))
    raise SystemExit(f"no result in:\n{out}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--hillsim", required=True)
    ap.add_argument("--decks", nargs="+", required=True)
    ap.add_argument("--pilots", nargs="+", required=True)
    ap.add_argument("--reference", default="skilled")
    ap.add_argument("--pairs", type=int, default=500)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out")
    args = ap.parse_args()
    rows = []
    with tempfile.TemporaryDirectory() as work:
        for pilot in args.pilots:
            for mine in args.decks:
                for theirs in args.decks:
                    r = play(args.hillsim, mine, theirs, pilot, args.reference, args.pairs, args.seed, work)
                    r.update(pilot=pilot, deck=os.path.basename(mine)[:-4], against=os.path.basename(theirs)[:-4], reference=args.reference, seed=args.seed)
                    rows.append(r)
                    print(f'{pilot} with {r["deck"]} vs {args.reference} with {r["against"]}: {r["rate"]:.1f}% [{r["low"]:.1f}-{r["high"]:.1f}] of {r["games"]} ({r["core_s"]:.0f} core-s)', flush=True)
    if args.out:
        with open(args.out, "w") as f:
            json.dump(rows, f, indent=1)
    print(json.dumps(rows))


if __name__ == "__main__":
    main()
