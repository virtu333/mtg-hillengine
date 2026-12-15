#!/usr/bin/env python3
"""Spell decks against creature decks: the one number the calibration gap comes down to.

    python3 sides.py REPORT            # spell side's game win rate over the 30 cross pairings
    python3 sides.py BASE REPORT...    # and each report's change from BASE, pairing by pairing

Development decks only. The simulator has the spell side at about 38%; the public data has
it at 48% (60 days) to 54% (30 days). Reports compared with BASE should be runs on the same
seeds (same --seed and --pairs), so that a pairing's two numbers share their deals; the
range given for a change is from the spread of the changes over the pairings.
"""
import json
import math
import sys

SPELL = ['4c-control', 'azorius-momo', 'dimir-midrange', 'dimir-reanimator', 'izzet-prowess', 'izzet-spellementals']
CREATURE = ['boros-momo', 'lifegain', 'mono-green-landfall', 'selesnya-aggro', 'selesnya-landfall']


def cells(path):
    """{(spell deck, creature deck): (spell side's wins, games)} of a report."""
    out = {}

    def add(key, w, n):
        w0, n0 = out.get(key, (0.0, 0))
        out[key] = (w0 + w, n0 + n)

    for s in json.load(open(path))['studies']:
        a, b = s['a']['name'], s['b']['name']
        g = s['games']
        n = g['w'] + g['l'] + g['d']
        w = g['w'] + 0.5 * g['d']
        if not n:
            continue
        if a in SPELL and b in CREATURE:
            add((a, b), w, n)
        elif b in SPELL and a in CREATURE:
            add((b, a), n - w, n)
    return out


def t95(df):
    """The two-sided 95% point of Student's t."""
    table = {1: 12.706, 2: 4.303, 3: 3.182, 4: 2.776, 5: 2.571, 6: 2.447, 7: 2.365, 8: 2.306, 9: 2.262, 10: 2.228, 12: 2.179, 15: 2.131, 20: 2.086, 25: 2.060, 29: 2.045, 30: 2.042, 40: 2.021, 60: 2.000}
    if df in table:
        return table[df]
    below = [k for k in table if k <= df]
    return table[max(below)] if below else table[1]


def pooled(c):
    w = sum(x[0] for x in c.values())
    n = sum(x[1] for x in c.values())
    return w / n, math.sqrt(w / n * (1 - w / n) / n), n


def main():
    paths = sys.argv[1:]
    if not paths:
        sys.exit(__doc__)
    base = cells(paths[0])
    if not base:
        sys.exit(f'{paths[0]}: no pairing of a spell deck with a creature deck')
    p, se, n = pooled(base)
    print(f'{paths[0]}: spell side {100 * p:.2f}% of {n} games in {len(base)} pairings (se {100 * se:.2f})')
    for d in SPELL:
        row = {k: v for k, v in base.items() if k[0] == d}
        if row:
            q, _, m = pooled(row)
            print(f'    {d:<22} {100 * q:5.1f}%  ({m} games)')
    for path in paths[1:]:
        c = cells(path)
        shared = [k for k in c if k in base]
        if len(shared) < 2:
            print(f'{path}: fewer than two pairings shared with the first report')
            continue
        p2, se2, n2 = pooled(c)
        diffs = [c[k][0] / c[k][1] - base[k][0] / base[k][1] for k in shared]
        mean = sum(diffs) / len(diffs)
        sd = math.sqrt(sum((x - mean) ** 2 for x in diffs) / (len(diffs) - 1))
        half = t95(len(diffs) - 1) * sd / math.sqrt(len(diffs))
        print(f'{path}: spell side {100 * p2:.2f}% of {n2} games (se {100 * se2:.2f}); change from the first report '
              f'{100 * mean:+.2f} points ({100 * (mean - half):+.2f} to {100 * (mean + half):+.2f}) over {len(shared)} pairings')
        for d in SPELL:
            ks = [k for k in shared if k[0] == d]
            if ks:
                print(f'    {d:<22} {100 * sum(c[k][0] / c[k][1] - base[k][0] / base[k][1] for k in ks) / len(ks):+5.1f}')


if __name__ == '__main__':
    main()
