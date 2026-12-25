#!/usr/bin/env python3
"""Read ai-ablate game files (--out FILE, one JSON object a game).

    read.py FILE.jsonl [FILE.jsonl ...]

The treatment plays both seats of every deal (seed, deck in seat 0, deck in
seat 1). A pair is up when it wins both games, down when it loses both, and
even otherwise; a setting that changes no decision plays the same game twice
and is even. Win rate = 50% + (up - down) / (2 * pairs), with the standard
error of that paired figure, and the two-sided sign test on up against down.

Below it, per deck: the treatment's record piloting the deck, and the
baseline's record piloting the same deck in the mirror-image games.
"""
import collections
import json
import math
import sys


def sign_test(up, down):
    n = up + down
    if n == 0:
        return 1.0
    tail = sum(math.comb(n, i) for i in range(min(up, down) + 1)) / 2**n
    return min(1.0, 2 * tail)


def read(path):
    pairs = collections.defaultdict(dict)
    treatment = collections.defaultdict(lambda: [0, 0])
    baseline = collections.defaultdict(lambda: [0, 0])
    unfinished = 0
    ms = [0.0, 0.0]
    decisions = [0, 0]
    with open(path) as lines:
        for line in lines:
            game = json.loads(line)
            seat = game["treatmentSeat"]
            pairs[(game["seed"], game["seat0"], game["seat1"])][seat] = game["result"]
            for side, who in ((0, seat), (1, 1 - seat)):
                ms[side] += game["decideMs"][who]
                decisions[side] += game["decisions"][who]
            if game["result"] == "none":
                unfinished += 1
                continue
            won = game["result"] == "win"
            other_deck = game["seat0"] if seat == 1 else game["seat1"]
            treatment[game["treatmentDeck"]][0 if won else 1] += 1
            baseline[other_deck][1 if won else 0] += 1

    up = down = even = 0
    for results in pairs.values():
        if len(results) < 2:
            continue
        both = (results[0], results[1])
        if both == ("win", "win"):
            up += 1
        elif both == ("loss", "loss"):
            down += 1
        else:
            even += 1
    n = up + down + even
    rate = 0.5 + (up - down) / (2 * n) if n else 0.5
    error = math.sqrt(((up + down) / n - ((up - down) / n) ** 2) / n) / 2 if n else 0.0
    name = path.rsplit("/", 1)[-1].removesuffix(".jsonl")
    print(
        f"{name}: {2 * n} games, treatment {100 * rate:.1f}% ± {100 * error:.1f}, "
        f"pairs +{up} -{down} ={even}, sign test p={sign_test(up, down):.3f}, "
        f"ms a decision {ms[0] / max(decisions[0], 1):.1f} against {ms[1] / max(decisions[1], 1):.1f}, "
        f"unfinished {unfinished}"
    )
    for deck in sorted(treatment):
        tw, tl = treatment[deck]
        bw, bl = baseline[deck]
        print(
            f"    {deck:24} treatment {tw:3}-{tl:<3} {100 * tw / max(tw + tl, 1):3.0f}%"
            f"   baseline {bw:3}-{bl:<3} {100 * bw / max(bw + bl, 1):3.0f}%"
        )


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for path in sys.argv[1:]:
        read(path)
