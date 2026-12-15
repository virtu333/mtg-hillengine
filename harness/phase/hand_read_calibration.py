#!/usr/bin/env python3
"""Calibration of Phase hand reads against the hands players really held.

Input: JSON lines written by ai-duel with PHASE_AI_CALIBRATE_OUT. Each game
writes one line per seat and reading strength, holding that seat's reads of its
opponent at every checkpoint and the hand the opponent really held then. All
strengths read the same checkpoints, so each is scored on the same card names:
every name any strength gave a chance to, or the hand held. The outcome is
whether the name was in the hand.

Reports the Brier score and log loss per strength (lower is better), over all
names and over "moved" names, those whose chance the evidence changed by more
than 0.1 between Counts and Full.

usage: hand_read_calibration.py FILE.jsonl [FILE.jsonl ...]
"""
import json
import math
import sys
from collections import defaultdict

EPS = 1e-3
NAMES = {0.0: "counts", 0.5: "standard", 1.0: "full"}


def main(paths):
    games = defaultdict(dict)
    for path in paths:
        with open(path) as fh:
            for line in fh:
                row = json.loads(line)
                games[(path, row["seed"], row["seat"])][row["strength"]] = row
    acc = defaultdict(lambda: defaultdict(lambda: [0, 0.0, 0.0]))
    checkpoints = 0
    for runs in games.values():
        strengths = sorted(runs)
        if not strengths:
            continue
        first = runs[strengths[0]]
        for i, hand in enumerate(first["actual"]):
            checkpoints += 1
            held = set(hand)
            reads = {s: {c["name"]: c["chance"] for c in runs[s]["reads"][i]["read"]["cards"]}
                     for s in strengths}
            names = set(held).union(*reads.values())
            for name in names:
                o = 1.0 if name in held else 0.0
                lo, hi = reads[strengths[0]].get(name, 0.0), reads[strengths[-1]].get(name, 0.0)
                groups = ["all", "moved" if abs(hi - lo) > 0.1 else "unmoved"]
                for s in strengths:
                    p = reads[s].get(name, 0.0)
                    q = min(max(p, EPS), 1 - EPS)
                    ll = -(o * math.log(q) + (1 - o) * math.log(1 - q))
                    for g in groups:
                        a = acc[g][s]
                        a[0] += 1
                        a[1] += (p - o) ** 2
                        a[2] += ll
    print(f"{checkpoints} checkpoints")
    print(f"{'names':8} {'strength':9} {'count':>7} {'brier':>7} {'logloss':>8}")
    for g in ("all", "moved", "unmoved"):
        for s in sorted(acc[g]):
            n, b, ll = acc[g][s]
            print(f"{g:8} {NAMES.get(s, s):9} {n:>7} {b / n:7.4f} {ll / n:8.4f}")


if __name__ == "__main__":
    main(sys.argv[1:])
