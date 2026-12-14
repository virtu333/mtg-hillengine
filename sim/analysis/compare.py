"""Sim matrix vs MTGDecks matrix: where does the simulator track real results?"""
import sys, json, math
import numpy as np
from common import *

OUT, SIM, DECKDIR = sys.argv[1], sys.argv[2], sys.argv[3]
MIN_N = int(sys.argv[4]) if len(sys.argv) > 4 else 20
cols, rows = load_outside(OUT)
rep, sim = load_sim(SIM)
names = sorted({k[0] for k in sim})
pairs = []
for i, a in enumerate(names):
    for b in names[i + 1:]:
        if MAP[a] == MAP[b]: continue
        o = outside_cell(rows, MAP[a], MAP[b])
        if not o or o[1] < MIN_N: continue
        sw, sn = sim[(a, b)]
        pairs.append(dict(a=a, b=b, out=o[0] / o[1], n=o[1], sim=sw / sn, cls=tuple(sorted((CLASS[a], CLASS[b])))))
def stats(ps):
    if len(ps) < 3: return None
    x = np.array([p['sim'] for p in ps]); y = np.array([p['out'] for p in ps]); w = np.array([p['n'] for p in ps], float)
    r = float(np.corrcoef(x, y)[0, 1])
    rk = lambda v: np.argsort(np.argsort(v))
    rho = float(np.corrcoef(rk(x), rk(y))[0, 1])
    # Agreement on the favourite where the outside cell is clearly not even (its 95% interval excludes 50%).
    clear = [p for p in ps if abs(p['out'] - 0.5) > 1.96 * math.sqrt(0.25 / p['n'])]
    agree = sum((p['sim'] > 0.5) == (p['out'] > 0.5) for p in clear)
    mae = float(np.average(np.abs(x - y), weights=w))
    # Slope of outside logit on sim logit: 1 = calibrated, near 0 = sim carries no signal.
    lg = lambda v: np.log(np.clip(v, 0.02, 0.98) / (1 - np.clip(v, 0.02, 0.98)))
    slope = float(np.polyfit(lg(x), lg(y), 1, w=np.sqrt(w))[0])
    return dict(cells=len(ps), pearson=r, spearman=rho, clear=len(clear), agree=agree, mae=mae, slope=slope)
out = {'min_n': MIN_N, 'all': stats(pairs), 'by_class': {}, 'pairs': pairs}
for c in sorted({p['cls'] for p in pairs}):
    out['by_class']['-'.join(c)] = stats([p for p in pairs if p['cls'] == c])
nocontrol = [p for p in pairs if 'control' not in p['cls']]
out['no_control'] = stats(nocontrol)
# Deck level: share-weighted sim win rate vs outside overall.
sh = shares(DECKDIR)
deck = {}
for a in names:
    tot = sum(sh[b] for b in names if b != a)
    simf = sum(sh[b] * sim[(a, b)][0] / sim[(a, b)][1] for b in names if b != a) / tot
    deck[a] = dict(sim_field=simf, outside_overall=rows[MAP[a]]['overall'][0], cls=CLASS[a])
out['deck'] = deck
x = [deck[a]['sim_field'] for a in names]; y = [deck[a]['outside_overall'] for a in names]
out['deck_spearman'] = float(np.corrcoef(np.argsort(np.argsort(x)), np.argsort(np.argsort(y)))[0, 1])
out['controls'] = [dict(deck=c['deck'], p=c['seat0_rate']['p'], ok=c['pass']) for c in rep['controls']]
print(json.dumps(out, indent=1))
