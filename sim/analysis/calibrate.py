"""Calibration of a sim report against the public matchup matrix, on development or held-out cells.

    python3 calibrate.py OUTSIDE SIM_REPORT... [--set dev|held|all] [--min-n 20] [--json] [--cells]

Several reports of the same pilots on different seeds are pooled: a pairing's win rate is the mean
over the reports that played it.

The decks are split once, before any tuning: the held-out decks' matchup numbers are not looked at
while the pilot is being worked on. A cell is held out if either deck is. 4c Sacrifice and Jund
Sacrifice share one public archetype (Jund Biotech), so they are held out together, and their sim
results against an opponent are averaged into one cell: the public matches are counted once.

What it reports for the chosen cells (those with at least MIN_N public matches):
  gap      match-weighted mean absolute difference between sim and public win rate, in points
  noise    the gap a perfect simulator would show from sampling alone (public n and sim n)
  extra    error beyond sampling, in points: sqrt(mean squared gap - mean sampling variance)
  rms z    gaps in units of their sampling error; 1.0 is what noise alone gives
  r        correlation of the two win rates around 50%
  slope    public logit on sim logit through even odds; 1 = calibrated, 0 = no signal
  favourite  agreement on who is favoured where the public cell is clearly not even

r and the slope count every cell from both decks' sides, so they don't depend on which deck is
listed first. The sim's own sampling noise pulls r and the slope toward zero even when the pilots
are perfect, so each is shown beside what a perfect simulator would get from these sample sizes,
and the slope is also given corrected for that noise (the sim's spread minus its sampling
variance in the denominator). "no spread" means the sim's cells differ by no more than its noise.

The last line of a block is the best the sim's numbers could do as they stand: its log-odds are
scaled by one factor fitted on the other cells, and the gap is measured on the cell left out. The
first line gives the gap of calling every cell even, which is what that has to beat.

PASS means all of: extra <= 7 points, corrected slope >= 0.5, favourite agreement >= 70%.
A game-1 report is turned into match win rates with p^2 (3 - 2p), which ignores sideboarding.
The sim's sampling error comes from the report's own interval for each pairing.

A second block scores the same cells with each deck's overall strength in the sim taken out: the
sim's logit for a pairing minus the difference of the two decks' average logits against every
other deck in the report. What is left is how much better or worse a pairing goes than the two
decks' averages say. It shows how much of the error is a deck being too strong or too weak in the
sim against everyone (which is mostly how well the pilot plays that deck) and how much is the
pairing itself. It is a diagnostic: PASS is judged on the first block only.
"""
import argparse, json, math, signal
import numpy as np
from common import MAP, CLASS, load_outside, outside_cell

HELD_OUT = ['azorius-control', 'dimir-control', 'izzet-mission', 'jund-sacrifice', '4c-sacrifice', 'mono-red-aggro']
PASS_EXTRA, PASS_SLOPE, PASS_FAV = 0.07, 0.5, 0.70
CLIP = 0.03


def load_sim(path):
    """(a, b) -> (match win rate of a, its standard error)."""
    r = json.load(open(path)); m = {}
    for s in r['studies']:
        a, b = s['a']['name'], s['b']['name']
        iv = s.get('win_rate') or {}
        se = (iv['hi'] - iv['lo']) / 3.92 if 'hi' in iv else None
        if s.get('unit') == 'game1' or not s.get('matches') or (s['matches']['w'] + s['matches']['l'] == 0):
            w, l = s['games']['w'], s['games']['l']
            n = max(w + l, 1); p = w / n
            floor = 0.5 * math.sqrt(max(p * (1 - p), 0.05) / n)
            se = max(se if se is not None else 2 * floor, floor)
            # Game wins to match wins: p^2 (3 - 2p), slope 6p(1 - p).
            pm = p * p * (3 - 2 * p); se = 6 * p * (1 - p) * se
        else:
            w, l = s['matches']['w'], s['matches']['l']
            n = max(w + l, 1); pm = w / n
            floor = 0.5 * math.sqrt(max(pm * (1 - pm), 0.05) / n)
            se = max(se if se is not None else 2 * floor, floor)
        m[(a, b)] = (pm, se); m[(b, a)] = (1 - pm, se)
    return r, m


def pool(sims):
    """Pairings averaged over the reports that have them (independent seeds)."""
    out = {}
    for k in {k for m in sims for k in m}:
        got = [m[k] for m in sims if k in m]
        out[k] = (sum(g[0] for g in got) / len(got), math.sqrt(sum(g[1] ** 2 for g in got)) / len(got))
    return out


def strengths(sim):
    """Each deck's average logit against every other deck in the report (least squares, sum zero)."""
    names = sorted({k[0] for k in sim}); idx = {d: i for i, d in enumerate(names)}
    X, y = [], []
    for (a, b), (p, _) in sim.items():
        if a < b:
            row = np.zeros(len(names)); row[idx[a]], row[idx[b]] = 1, -1
            X.append(row); y.append(float(logit(np.array([p]))[0]))
    X.append(np.ones(len(names))); y.append(0.0)
    s = np.linalg.lstsq(np.array(X), np.array(y), rcond=None)[0]
    return {d: float(s[idx[d]]) for d in names}


def without_strengths(sim):
    """The sim with each deck's overall strength taken out, and the strengths."""
    st = strengths(sim); out = {}
    for (a, b), (p, se) in sim.items():
        pc = min(max(p, CLIP), 1 - CLIP)
        q = 1 / (1 + math.exp(-(math.log(pc / (1 - pc)) - (st[a] - st[b]))))
        out[(a, b)] = (q, se * q * (1 - q) / (pc * (1 - pc)))
    return out, st


def cells(rows, sim, which, min_n, held, merge=True):
    """One cell per pair of public archetypes; decks that share an archetype are averaged."""
    names = sorted({k[0] for k in sim}); groups = {}
    for d in names:
        groups.setdefault(MAP[d] if merge else d, []).append(d)
    keys = sorted(groups, key=lambda k: groups[k][0]); out = []
    for i, ka in enumerate(keys):
        for kb in keys[i + 1:]:
            da, db = groups[ka], groups[kb]
            if MAP[da[0]] == MAP[db[0]]:
                continue
            is_held = any(d in held for d in da + db)
            if (which == 'dev' and is_held) or (which == 'held' and not is_held):
                continue
            o = outside_cell(rows, MAP[da[0]], MAP[db[0]])
            if not o or o[1] < min_n:
                continue
            got = [sim[(a, b)] for a in da for b in db if (a, b) in sim]
            if not got:
                continue
            p = sum(g[0] for g in got) / len(got)
            se = math.sqrt(sum(g[1] ** 2 for g in got)) / len(got)
            out.append(dict(a='+'.join(da), b='+'.join(db), real=o[0] / o[1], n=o[1], sim=p, sim_se=se,
                            cls=tuple(sorted((CLASS[da[0]], CLASS[db[0]])))))
    return out


def logit(v):
    v = np.clip(v, CLIP, 1 - CLIP)
    return np.log(v / (1 - v))


def relation(x, y, w, vlx):
    """Correlation around 50% and the logit slope through even odds, raw and noise-corrected."""
    dx, dy = x - 0.5, y - 0.5
    sxx, syy = float(np.sum(dx * dx)), float(np.sum(dy * dy))
    r = float(np.sum(dx * dy) / math.sqrt(sxx * syy)) if sxx > 0 and syy > 0 else float('nan')
    lx, ly = logit(x), logit(y)
    num, den = float(np.sum(w * lx * ly)), float(np.sum(w * lx * lx))
    raw = num / den if den > 0 else float('nan')
    real = den - float(np.sum(w * vlx))
    # Less than a quarter of the sim's spread being real is too little to divide by.
    fixed = num / real if den > 0 and real > 0.25 * den else float('nan')
    return r, raw, fixed, (max(real, 0.0) / den if den > 0 else 0.0)


def summary(ps, draws=4000, seed=7):
    if len(ps) < 3:
        return None
    x = np.array([p['sim'] for p in ps]); y = np.array([p['real'] for p in ps]); w = np.array([p['n'] for p in ps], float)
    sx = np.array([p['sim_se'] for p in ps])
    xs = np.clip(x, CLIP, 1 - CLIP)
    var = xs * (1 - xs) / w + sx ** 2
    gap = float(np.average(np.abs(x - y), weights=w))
    noise = float(np.average(np.sqrt(var) * math.sqrt(2 / math.pi), weights=w))
    extra2 = float(np.average((x - y) ** 2 - var, weights=w))
    extra = math.sqrt(extra2) if extra2 > 0 else 0.0
    rmsz = float(np.sqrt(np.mean((x - y) ** 2 / var)))
    vlx = (sx / (xs * (1 - xs))) ** 2
    r, raw, fixed, share = relation(x, y, w, vlx)
    # A perfect simulator: the true rates are the sim's, shrunk by the share of its spread that is
    # real; the sim's noise and the public sample are both drawn again.
    rng = np.random.default_rng(seed)
    lt = math.sqrt(share) * logit(x); t = 1 / (1 + np.exp(-lt)); ref = []
    for _ in range(draws):
        xx = 1 / (1 + np.exp(-(lt + rng.normal(0, np.sqrt(vlx)))))
        yy = rng.binomial(w.astype(int), t) / w
        ref.append(relation(xx, yy, w, vlx)[:2])
    q = lambda k: [float(v) for v in np.nanpercentile([v[k] for v in ref], [5, 50, 95])]
    clear = [p for p in ps if abs(p['real'] - 0.5) > 1.96 * math.sqrt(0.25 / p['n'])]
    agree = sum((p['sim'] > 0.5) == (p['real'] > 0.5) for p in clear)
    fav = agree / len(clear) if clear else float('nan')
    ok = extra <= PASS_EXTRA and fixed >= PASS_SLOPE and (not clear or fav >= PASS_FAV)
    return dict(cells=len(ps), matches=int(w.sum()), gap=gap, noise=noise, extra=extra, rms_z=rmsz, pearson=r,
                pearson_if_perfect=q(0), slope_raw=raw, slope_raw_if_perfect=q(1), slope=fixed, real_spread=share,
                clear=len(clear), agree=agree, passed=bool(ok))


def shrunk_gap(ps):
    """The gap when the sim's log-odds are scaled to fit the other cells and tested on the one left out."""
    if len(ps) < 4:
        return float('nan')
    x = logit(np.array([p['sim'] for p in ps])); real = np.array([p['real'] for p in ps])
    y = logit(real); n = np.array([p['n'] for p in ps], float)
    w = n * np.clip(real, 0.2, 0.8) * (1 - np.clip(real, 0.2, 0.8))
    num, den = w * x * y, w * x * x
    pred = np.zeros(len(ps))
    for i in range(len(ps)):
        d = den.sum() - den[i]
        pred[i] = 1 / (1 + math.exp(-((num.sum() - num[i]) / d if d > 0 else 0.0) * x[i]))
    return float(np.average(np.abs(pred - real), weights=n))


def decks(ps):
    """Each deck against the same opponents in both sources, match-weighted."""
    out = {}
    for p in ps:
        for d, real, sim in ((p['a'], p['real'], p['sim']), (p['b'], 1 - p['real'], 1 - p['sim'])):
            e = out.setdefault(d, dict(n=0, real=0.0, sim=0.0))
            e['n'] += p['n']; e['real'] += real * p['n']; e['sim'] += sim * p['n']
    for e in out.values():
        e['real'] /= e['n']; e['sim'] /= e['n']
    return out


def main():
    if hasattr(signal, 'SIGPIPE'):  # quiet under `| head`; Windows has no SIGPIPE
        signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    ap = argparse.ArgumentParser()
    ap.add_argument('outside'); ap.add_argument('sim', nargs='+')
    ap.add_argument('--set', default='dev', choices=['dev', 'held', 'all'])
    ap.add_argument('--min-n', type=int, default=20)
    ap.add_argument('--json', action='store_true')
    ap.add_argument('--cells', action='store_true', help='list every cell')
    a = ap.parse_args()
    _, rows = load_outside(a.outside)
    sim = pool([load_sim(f)[1] for f in a.sim])
    ps = cells(rows, sim, a.set, a.min_n, HELD_OUT)
    s = summary(ps)
    dk = decks(cells(rows, sim, a.set, a.min_n, HELD_OUT, merge=False))
    flat, st = without_strengths(sim)
    ps2 = cells(rows, flat, a.set, a.min_n, HELD_OUT)
    s2 = summary(ps2)
    even = float(np.average([abs(p['real'] - 0.5) for p in ps], weights=[p['n'] for p in ps])) if ps else float('nan')
    if a.json:
        print(json.dumps(dict(set=a.set, min_n=a.min_n, summary=s, decks=dk, cells=ps, even_gap=even, scaled_gap=shrunk_gap(ps),
                              without_strengths=dict(summary=s2, cells=ps2, strengths=st, scaled_gap=shrunk_gap(ps2))), indent=1)); return
    if not s:
        print(f'{a.set}: fewer than 3 cells with {a.min_n}+ public matches'); return
    f = lambda v: 'no spread' if v != v else f'{v:.2f}'

    def lines(s, cs):
        rl, rm, rh = s['pearson_if_perfect']; sl, sm, sh = s['slope_raw_if_perfect']
        print(f"  gap {100*s['gap']:.1f} points (noise alone {100*s['noise']:.1f}); extra error {100*s['extra']:.1f} points; rms z {s['rms_z']:.2f}")
        print(f"  r {f(s['pearson'])} (a perfect sim: {rm:.2f}, 90% range {rl:.2f} to {rh:.2f}); slope {f(s['slope'])} corrected, {f(s['slope_raw'])} raw "
              f"(a perfect sim raw: {sm:.2f}, {sl:.2f} to {sh:.2f}); favourite {s['agree']} of {s['clear']} clear cells")
        print(f"  scaled to fit the other cells, each cell left out in turn: gap {100*shrunk_gap(cs):.1f}")

    print(f"{a.set} cells: {s['cells']} with {a.min_n}+ public matches ({s['matches']} matches); calling every cell even has a gap of {100*even:.1f}")
    lines(s, ps)
    print(f"  {'PASS' if s['passed'] else 'not passing'} (needs extra <= {100*PASS_EXTRA:.0f}, corrected slope >= {PASS_SLOPE}, favourite >= {100*PASS_FAV:.0f}%)")
    print("  with each deck's overall sim strength taken out (diagnostic):")
    lines(s2, ps2)
    print('  deck                   public   sim   diff   matches   sim strength (logit)')
    for d in sorted(dk, key=lambda d: dk[d]['sim'] - dk[d]['real']):
        e = dk[d]
        print(f"  {d:22} {100*e['real']:5.1f} {100*e['sim']:6.1f} {100*(e['sim']-e['real']):+6.1f} {e['n']:8d}   {st[d]:+.2f}")
    if a.cells:
        print('  cell                                      public     n    sim   z')
        zs = lambda p: (p['sim'] - p['real']) / math.sqrt(max(p['sim'] * (1 - p['sim']), CLIP) / p['n'] + p['sim_se'] ** 2)
        for p in sorted(ps, key=lambda p: -abs(zs(p))):
            print(f"  {p['a']:20} {p['b']:20} {100*p['real']:5.0f} {p['n']:5d} {100*p['sim']:6.1f} {zs(p):+5.1f}")


if __name__ == '__main__':
    main()
