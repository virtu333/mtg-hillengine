#!/usr/bin/env python3
"""Which of two pilots plays better: the same pairings twice, pilots swapped.

For each pairing A vs B it runs game 1s with pilot X on A and pilot Y on B,
then with Y on A and X on B, on the same seeds. X's edge on the pairing is
the average of "A's win rate under X" and "B's win rate under X": the decks'
own strength cancels. Prints each pairing and the mean with a 95% range (on
the wide side: it counts games as independent, and the two runs share deals).

    python3 versus.py X Y DECK DECK [DECK...] [--pairs N] [--seed S] [--all]

By default each deck meets the next one in the list (a ring); --all plays
every pairing.
"""
import argparse
import json
import math
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
HILLSIM = os.path.join(HERE, "..", "target", "release", "hillsim")


def run(a, b, pilot_a, pilot_b, pairs, seed):
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as f:
        out = f.name
    name = lambda p: os.path.splitext(os.path.basename(p))[0]
    cmd = [HILLSIM, "run", a, b, "--pilot", pilot_a, "--pilot-for", f"{name(b)}={pilot_b}", "--pairs", str(pairs),
           "--seed", str(seed), "--controls", "0", "--unit", "game1", "--board", "none", "--out", out]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
    with open(out) as f:
        study = json.load(f)["studies"][0]
    os.unlink(out)
    g = study["games"]
    n = g["w"] + g["l"] + g["d"]
    unresolved = study["unresolved"]["unfinished"] + study["unresolved"]["engine_errors"]
    return ((g["w"] + 0.5 * g["d"]) / n if n else None), n, unresolved


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("x")
    ap.add_argument("y")
    ap.add_argument("decks", nargs="+")
    ap.add_argument("--pairs", type=int, default=40)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--all", action="store_true")
    args = ap.parse_args()
    decks = args.decks
    if args.all:
        pairings = [(a, b) for i, a in enumerate(decks) for b in decks[i + 1:]]
    else:
        pairings = [(decks[i], decks[(i + 1) % len(decks)]) for i in range(len(decks))] if len(decks) > 2 else [(decks[0], decks[1])]
    edges = []
    games = 0
    for a, b in pairings:
        if os.path.basename(a) == os.path.basename(b):
            continue
        p1, n1, u1 = run(a, b, args.x, args.y, args.pairs, args.seed)
        p2, n2, u2 = run(a, b, args.y, args.x, args.pairs, args.seed)
        if p1 is None or p2 is None:
            print(f"{os.path.basename(a)} {os.path.basename(b)}: no game resolved, left out", flush=True)
            continue
        edge = (p1 + (1 - p2)) / 2
        edges.append(edge)
        games += n1 + n2
        name = lambda p: os.path.splitext(os.path.basename(p))[0]
        note = f"  ({u1 + u2} unresolved)" if u1 + u2 else ""
        print(f"{name(a):22s} {name(b):22s} {args.x} wins {edge * 100:5.1f}%  (as {name(a)} {p1 * 100:.0f}%, as {name(b)} {(1 - p2) * 100:.0f}%){note}", flush=True)
    if not edges:
        sys.exit("no pairing resolved a game")
    mean = sum(edges) / len(edges)
    # Games counted as independent. The two runs of a pairing share their
    # deals, which makes the true range somewhat narrower than this one.
    se = math.sqrt(mean * (1 - mean) / games)
    print(f"{args.x} against {args.y}: {mean * 100:.1f}% over {games} games (95% range {100 * (mean - 1.96 * se):.1f} to {100 * (mean + 1.96 * se):.1f})")


if __name__ == "__main__":
    sys.exit(main())
