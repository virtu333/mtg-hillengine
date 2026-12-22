#!/usr/bin/env python3
"""Fit the strategic model (sim/src/strat.rs) to positions from `hillsim strat-dump`.

    python3 fit_strat.py DUMP.f32 [DUMP.f32 ...] --out weights.tsv [--l2 1.0] [--drop NAME ...] [--pooled]

Each row of a dump is the position at the start of a turn as the model's inputs, with
whether the player on turn went on to win. The fit is a logistic regression: one weight
an input, pulled towards zero by --l2 (the weight on "on turn" is not pulled). One game
in ten is held back, by its number, and the fit is scored on those: log loss, how often
the favoured side won, and the same for the hand-set evaluation alone, which is the bar
to beat. The weights file is read by `--pilot skilled@weights.tsv`.

Each matchup (deck on turn, other deck) has a constant of its own in the fit, which is left
out of the weights file. Without them (--pooled, the only fit until 2026-12-22) an input that is
common in one deck takes on how that deck does: cards in a graveyard read as a bad thing to have,
because the deck that fills its graveyard loses in the simulator. The model is used to choose
between cards inside one game, so only what an input is worth inside a matchup matters. The
held-back scores are given with the constants; the model without them is a little worse at
naming the winner of a game between two decks it can't tell apart, and that is not its job.

It also prints, deck by deck, how far the model is off on the held-back games. The model
knows no card or deck by name, so a deck that wins more than its positions look says
where the inputs miss something.
"""
import argparse
import json
import os
import sys

import numpy as np

HEAD = 5  # game, deck on turn, other deck, turn, won


def load(paths):
    rows, columns, decks = [], None, None
    for p in paths:
        meta = json.load(open(os.path.splitext(p)[0] + '.json'))
        if columns is None:
            columns, decks = meta['columns'], meta['decks']
        elif columns != meta['columns'] or decks != meta['decks']:
            sys.exit(f'{p}: other columns or decks than the first dump')
        a = np.fromfile(p, dtype='<f4')
        rows.append(a.reshape(-1, len(columns)))
        print(f'{p}: {meta["summary"]}')
    return np.concatenate(rows), columns, decks


def fit(x, y, l2, free):
    """Newton's method on the penalized log loss. `free` marks weights not pulled to zero."""
    n, d = x.shape
    w = np.zeros(d)
    pen = np.where(free, 0.0, l2)
    for _ in range(50):
        p = 1.0 / (1.0 + np.exp(-(x @ w)))
        g = x.T @ (p - y) + pen * w
        h = (x * (p * (1 - p))[:, None]).T @ x + np.diag(pen + 1e-9)
        step = np.linalg.solve(h, g)
        w -= step
        if np.abs(step).max() < 1e-7:
            break
    return w


def loss(p, y):
    p = np.clip(p, 1e-6, 1 - 1e-6)
    return float(-(y * np.log(p) + (1 - y) * np.log(1 - p)).mean())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('dumps', nargs='+')
    ap.add_argument('--out')
    ap.add_argument('--l2', type=float, default=1.0)
    ap.add_argument('--drop', action='append', default=[], help='leave this input out (weight 0)')
    ap.add_argument('--pooled', action='store_true', help='no constant for each matchup')
    args = ap.parse_args()
    data, columns, decks = load(args.dumps)
    names = columns[HEAD:]
    game, on_turn, turn, y = data[:, 0].astype(np.int64), data[:, 1].astype(int), data[:, 3], data[:, 4].astype(float)
    x = data[:, HEAD:].astype(float)
    for name in args.drop:
        if name not in names:
            sys.exit(f'no input named "{name}"')
    keep = np.array([n not in args.drop for n in names])
    held = (game * 2654435761 % 2**32) % 10 == 0
    tr, he = ~held, held
    free = np.array([n == 'on turn' for n in names])
    w = np.zeros(len(names))
    k = len(decks)
    matchup = on_turn * k + data[:, 2].astype(int)
    own = np.zeros((len(y), 0 if args.pooled else k * k))
    if not args.pooled:
        own[np.arange(len(y)), matchup] = 1.0
    both = np.concatenate([x[:, keep], own], axis=1)
    fitted = fit(both[tr], y[tr], args.l2, np.concatenate([free[keep], np.zeros(own.shape[1], bool)]))
    w[keep] = fitted[:keep.sum()]
    p = 1.0 / (1.0 + np.exp(-(both @ fitted)))
    alone = 1.0 / (1.0 + np.exp(-(x @ w)))
    base = np.full(he.sum(), y[tr].mean())
    # The bar: the hand-set evaluation alone, with the same turn terms.
    bar_cols = np.array([n in ('on turn', 'hand-set evaluation', 'early turn', 'I played first') for n in names])
    wb = fit(x[tr][:, bar_cols], y[tr], 0.0, free[bar_cols])
    pb = 1.0 / (1.0 + np.exp(-(x[:, bar_cols] @ wb)))
    print(f'{tr.sum()} positions fitted ({len(np.unique(game[tr]))} games), {he.sum()} held back ({len(np.unique(game[he]))} games)')
    print('held-back positions:           log loss   favoured side won')
    print(f'  always the average           {loss(base, y[he]):.4f}     {100 * max(y[he].mean(), 1 - y[he].mean()):.1f}%')
    print(f'  hand-set evaluation alone    {loss(pb[he], y[he]):.4f}     {100 * ((pb[he] >= 0.5) == (y[he] > 0.5)).mean():.1f}%')
    print(f'  this model                   {loss(p[he], y[he]):.4f}     {100 * ((p[he] >= 0.5) == (y[he] > 0.5)).mean():.1f}%')
    if not args.pooled:
        print(f'  its weights alone            {loss(alone[he], y[he]):.4f}     {100 * ((alone[he] >= 0.5) == (y[he] > 0.5)).mean():.1f}%')
    for lo, hi in ((1, 4), (5, 8), (9, 14), (15, 99)):
        m = he & (turn >= lo) & (turn <= hi)
        if m.sum():
            print(f'    turns {lo}-{hi}: {loss(p[m], y[m]):.4f} against {loss(pb[m], y[m]):.4f} for the hand-set evaluation ({m.sum()} positions)')
    sd = x[tr].std(axis=0)
    print('\nweights (effect: the weight times the spread of its input, what a typical difference is worth in log-odds):')
    for i in np.argsort(-np.abs(w * sd)):
        if keep[i]:
            print(f'  {w[i]:+8.3f}  effect {w[i] * sd[i]:+6.3f}  {names[i]}')
    print('\nheld-back positions by the deck on turn (won, predicted, difference in points):')
    for i, name in enumerate(decks):
        m = he & (on_turn == i)
        if m.sum():
            print(f'  {name:<22} {100 * y[m].mean():5.1f}  {100 * p[m].mean():5.1f}  {100 * (y[m].mean() - p[m].mean()):+5.1f}   ({m.sum()} positions)')
    if args.out:
        with open(args.out, 'w') as f:
            f.write('# hillsim strategic model\n')
            f.write(f'# fitted by analysis/fit_strat.py (l2 {args.l2}, {"pooled" if args.pooled else "a constant for each matchup, left out here"}) to {tr.sum()} positions of {len(np.unique(game[tr]))} games\n')
            for d in args.dumps:
                f.write(f'# {os.path.basename(d)}: {json.load(open(os.path.splitext(d)[0] + ".json"))["summary"]}\n')
            f.write(f'# held back: log loss {loss(p[he], y[he]):.4f} (hand-set evaluation alone {loss(pb[he], y[he]):.4f}), favoured side won {100 * ((p[he] >= 0.5) == (y[he] > 0.5)).mean():.1f}%\n')
            for n, v in zip(names, w):
                f.write(f'{n}\t{v:.5f}\n')
        print(f'\nwrote {args.out}')


if __name__ == '__main__':
    main()
