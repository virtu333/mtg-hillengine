"""Calibration of a sim report against the public matchup matrix, on development or held-out cells.

    python3 calibrate.py OUTSIDE SIM_REPORT [--set dev|held|all] [--min-n 20] [--json]

The decks are split once, before any tuning: the held-out decks' matchup numbers are not looked at
while the pilot is being worked on. A cell is held out if either deck is. 4c Sacrifice and Jund
Sacrifice share one public archetype (Jund Biotech), so they are held out together.

What it reports for the chosen cells (those with at least MIN_N public matches):
  gap      match-weighted mean absolute difference between sim and public win rate, in points
  noise    the gap a perfect simulator would show from sampling alone (public n and sim n)
  extra    error beyond sampling, in points: sqrt(mean squared gap - mean sampling variance)
  rms z    gaps in units of their sampling error; 1.0 is what noise alone gives
  r        Pearson correlation, beside the range a perfect simulator would get from these n
  slope    public logit on sim logit; 1 = calibrated, 0 = no signal
  favourite  agreement on who is favoured where the public cell is clearly not even

PASS means all of: extra <= 7 points, slope >= 0.5, favourite agreement >= 70%.
A game-1 report is turned into match win rates with p^2 (3 - 2p), which ignores sideboarding.
"""
import argparse, json, math, random
import numpy as np
from common import MAP, CLASS, load_outside, outside_cell

HELD_OUT = ['azorius-control', 'dimir-control', 'izzet-mission', 'jund-sacrifice', '4c-sacrifice', 'mono-red-aggro']
PASS_EXTRA, PASS_SLOPE, PASS_FAV = 0.07, 0.5, 0.70


def load_sim(path):
    r = json.load(open(path)); m = {}
    for s in r['studies']:
        a, b = s['a']['name'], s['b']['name']
        if s.get('unit') == 'game1' or (s['matches']['w'] + s['matches']['l'] == 0):
            w, l = s['games']['w'], s['games']['l']
            p = w / max(w + l, 1); pm = p * p * (3 - 2 * p)
            # Two games carry about the information of one match.
            n = max((w + l) / 2.0, 1)
        else:
            w, l = s['matches']['w'], s['matches']['l']
            pm = w / max(w + l, 1); n = max(w + l, 1)
        m[(a, b)] = (pm, n); m[(b, a)] = (1 - pm, n)
    return r, m


def cells(rows, sim, which, min_n, held):
    names = sorted({k[0] for k in sim}); out = []
    for i, a in enumerate(names):
        for b in names[i + 1:]:
            if MAP[a] == MAP[b]:
                continue
            is_held = a in held or b in held
            if (which == 'dev' and is_held) or (which == 'held' and not is_held):
                continue
            o = outside_cell(rows, MAP[a], MAP[b])
            if not o or o[1] < min_n:
                continue
            p, n = sim[(a, b)]
            out.append(dict(a=a, b=b, real=o[0] / o[1], n=o[1], sim=p, sim_n=n, cls=tuple(sorted((CLASS[a], CLASS[b])))))
    return out


def summary(ps, draws=4000, seed=7):
    if len(ps) < 3:
        return None
    x = np.array([p['sim'] for p in ps]); y = np.array([p['real'] for p in ps]); w = np.array([p['n'] for p in ps], float)
    xs = np.clip(x, 0.03, 0.97)
    var = xs * (1 - xs) / w + xs * (1 - xs) / np.array([p['sim_n'] for p in ps], float)
    gap = float(np.average(np.abs(x - y), weights=w))
    noise = float(np.average(np.sqrt(var) * math.sqrt(2 / math.pi), weights=w))
    extra2 = float(np.average((x - y) ** 2 - var, weights=w))
    extra = math.sqrt(extra2) if extra2 > 0 else 0.0
    rmsz = float(np.sqrt(np.mean((x - y) ** 2 / var)))
    r = float(np.corrcoef(x, y)[0, 1]) if np.std(x) > 0 and np.std(y) > 0 else float('nan')
    # What r would a perfect simulator get? Draw public results from the sim's own rates.
    rng = random.Random(seed); null = []
    for _ in range(draws):
        yy = np.array([sum(rng.random() < p for _ in range(int(n))) / n for p, n in zip(xs, w)])
        if np.std(yy) > 0 and np.std(x) > 0:
            null.append(float(np.corrcoef(x, yy)[0, 1]))
    null.sort()
    lg = lambda v: np.log(np.clip(v, 0.03, 0.97) / (1 - np.clip(v, 0.03, 0.97)))
    slope = float(np.polyfit(lg(x), lg(y), 1, w=np.sqrt(w))[0]) if np.std(x) > 0 else 0.0
    clear = [p for p in ps if abs(p['real'] - 0.5) > 1.96 * math.sqrt(0.25 / p['n'])]
    agree = sum((p['sim'] > 0.5) == (p['real'] > 0.5) for p in clear)
    fav = agree / len(clear) if clear else float('nan')
    ok = extra <= PASS_EXTRA and slope >= PASS_SLOPE and (not clear or fav >= PASS_FAV)
    return dict(cells=len(ps), matches=int(w.sum()), gap=gap, noise=noise, extra=extra, rms_z=rmsz, pearson=r,
                pearson_if_perfect=[null[len(null) // 20], null[len(null) // 2], null[-len(null) // 20]] if null else None,
                slope=slope, clear=len(clear), agree=agree, passed=bool(ok))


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
    ap = argparse.ArgumentParser()
    ap.add_argument('outside'); ap.add_argument('sim')
    ap.add_argument('--set', default='dev', choices=['dev', 'held', 'all'])
    ap.add_argument('--min-n', type=int, default=20)
    ap.add_argument('--json', action='store_true')
    ap.add_argument('--cells', action='store_true', help='list every cell')
    a = ap.parse_args()
    _, rows = load_outside(a.outside)
    rep, sim = load_sim(a.sim)
    ps = cells(rows, sim, a.set, a.min_n, HELD_OUT)
    s = summary(ps)
    dk = decks(ps)
    if a.json:
        print(json.dumps(dict(set=a.set, min_n=a.min_n, summary=s, decks=dk, cells=ps), indent=1)); return
    if not s:
        print(f'{a.set}: fewer than 3 cells with {a.min_n}+ public matches'); return
    lo, mid, hi = s['pearson_if_perfect'] or (float('nan'),) * 3
    print(f"{a.set} cells: {s['cells']} with {a.min_n}+ public matches ({s['matches']} matches)")
    print(f"  gap {100*s['gap']:.1f} points (noise alone {100*s['noise']:.1f}); extra error {100*s['extra']:.1f} points; rms z {s['rms_z']:.2f}")
    print(f"  r {s['pearson']:.2f} (a perfect sim: {mid:.2f}, 90% range {lo:.2f} to {hi:.2f}); slope {s['slope']:.2f}; favourite {s['agree']} of {s['clear']} clear cells")
    print(f"  {'PASS' if s['passed'] else 'not passing'} (needs extra <= {100*PASS_EXTRA:.0f}, slope >= {PASS_SLOPE}, favourite >= {100*PASS_FAV:.0f}%)")
    print('  deck                   public   sim   diff   matches')
    for d in sorted(dk, key=lambda d: dk[d]['sim'] - dk[d]['real']):
        e = dk[d]
        print(f"  {d:22} {100*e['real']:5.1f} {100*e['sim']:6.1f} {100*(e['sim']-e['real']):+6.1f} {e['n']:8d}")
    if a.cells:
        print('  cell                                      public     n    sim   z')
        for p in sorted(ps, key=lambda p: -(abs(p['sim'] - p['real']) / math.sqrt(0.25 / p['n']))):
            z = (p['sim'] - p['real']) / math.sqrt(max(p['sim'] * (1 - p['sim']), 0.03) * (1 / p['n'] + 1 / p['sim_n']))
            print(f"  {p['a']:20} {p['b']:20} {100*p['real']:5.0f} {p['n']:5d} {100*p['sim']:6.1f} {z:+5.1f}")


if __name__ == '__main__':
    main()
