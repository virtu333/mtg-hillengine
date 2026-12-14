"""Weighted deck pick for SCG CON St. Louis from outside matchup data, with ranges.

Each Monte Carlo draw samples (1) every matchup cell from a beta posterior built from MTGDecks
counts, discounted and shrunk toward 50%, (2) a field around today's MTGGoldfish shares, and
(3) a level-1 shift: a share s of the room moves to the three decks that do best against it.
A Swiss event is played out for that draw to get the field at each record (the win bracket),
then each candidate's record distribution is computed exactly round by round against it.
Day two = 6+ wins in 9 rounds; invite proxy = 11+ and 12+ wins in 15. Draws are ignored."""
import sys, json
import numpy as np
from common import *

OUT, DECKDIR = sys.argv[1], sys.argv[2]
import os
SEL_ROW = os.environ.get('SEL_ROW', 'Selesnya Gearhulk')
OTHER_NEUTRAL = os.environ.get('OTHER_NEUTRAL') == '1'
DISCOUNT, PRIOR, FIELD_CONC, DRAWS, PLAYERS = 0.5, 10.0, 150.0, 600, 1024
rng = np.random.default_rng(20261214)
MAP = dict(MAP); MAP['selesnya-aggro'] = SEL_ROW
cols, rows = load_outside(OUT)
sh = shares(DECKDIR)
OPP = DECKS + ['other']
K = len(OPP)
mapped = set(MAP.values())
other_arch = [c for c in cols if c not in mapped]

# Beta parameters per ordered pair (i<j sampled, j,i = 1 - p).
A = np.full((K, K), PRIOR / 2); B = np.full((K, K), PRIOR / 2); N = np.zeros((K, K))
def counts(i, j):
    if OPP[i] == 'other' and OPP[j] == 'other': return None
    if OTHER_NEUTRAL and 'other' in (OPP[i], OPP[j]): return None
    if OPP[j] == 'other':
        w = n = 0
        for c in other_arch:
            x = outside_cell(rows, MAP[OPP[i]], c)
            if x: w += x[0]; n += x[1]
        return (w, n) if n else None
    if OPP[i] == 'other':
        x = counts(j, i); return (x[1] - x[0], x[1]) if x else None
    if MAP[OPP[i]] == MAP[OPP[j]]: return None  # same archetype: treat as a mirror
    return outside_cell(rows, MAP[OPP[i]], MAP[OPP[j]])
for i in range(K):
    for j in range(K):
        if i == j: continue
        x = counts(i, j)
        if x:
            A[i, j] += DISCOUNT * x[0]; B[i, j] += DISCOUNT * (x[1] - x[0]); N[i, j] = x[1]

base = np.array([sh[d] for d in DECKS] + [1 - sum(sh.values())])

def sample_matrix():
    P = np.full((K, K), 0.5)
    iu = np.triu_indices(K, 1)
    p = rng.beta(A[iu], B[iu]); P[iu] = p; P[(iu[1], iu[0])] = 1 - p
    return P

DAY2_ROUNDS, DAY2_WINS = 9, 6

def swiss_brackets(P, field, rounds=15):
    """Play a Swiss event with a day-two cut (6+ wins after 9 rounds); return opp[(r, w)] = deck mix
    faced in round r (0-based) by a player with w wins."""
    decks = rng.choice(K, size=PLAYERS, p=field)
    wins = np.zeros(PLAYERS, int); alive = np.ones(PLAYERS, bool); mix = {}
    for r in range(rounds):
        if r == DAY2_ROUNDS: alive &= wins >= DAY2_WINS
        idx = np.flatnonzero(alive)
        order = idx[np.lexsort((rng.random(len(idx)), -wins[idx]))]
        if len(order) % 2: order = order[:-1]  # the lowest player gets the bye
        a, b = order[0::2], order[1::2]
        for x, y in ((a, b), (b, a)):
            for w in np.unique(wins[x]):
                sel = wins[x] == w
                mix.setdefault((r, w), np.zeros(K))
                mix[(r, w)] += np.bincount(decks[y[sel]], minlength=K)
        pa = P[decks[a], decks[b]]
        aw = rng.random(len(a)) < pa
        wins[a] += aw; wins[b] += ~aw
    return mix

def opponents(mix, r, w, field, need=30):
    """Deck mix met at (r, w); pools neighbouring records in the same round when that bracket is thin."""
    tot = np.zeros(K)
    for d in range(0, r + 2):
        for ww in {w - d, w + d}:
            m = mix.get((r, ww))
            if m is not None: tot = tot + m
        if tot.sum() >= need: return tot / tot.sum()
    return field

def record_dist(i, P, mix, field, rounds):
    """Exact distribution of wins over `rounds`, with the day-two cut when the event runs past it."""
    dist = np.zeros(rounds + 1); dist[0] = 1
    for r in range(rounds):
        if r == DAY2_ROUNDS: dist[:DAY2_WINS] = 0
        nd = np.zeros(rounds + 1)
        for w in range(r + 1):
            if dist[w] == 0: continue
            p = float(opponents(mix, r, w, field) @ P[i])
            nd[w + 1] += dist[w] * p; nd[w] += dist[w] * (1 - p)
        dist = nd
    return dist

def run(shift):
    res = {c: {k: [] for k in ('room', 'bracket', 'day2', 'r11', 'r12')} for c in CANDIDATES}
    for _ in range(DRAWS):
        P = sample_matrix()
        field = rng.dirichlet(base * FIELD_CONC)
        if shift:
            ev = P @ field
            top = np.argsort(-ev[:-1])[:3]
            moved = np.zeros(K); moved[top] = 1 / 3
            field = (1 - shift) * field + shift * moved
        mix = swiss_brackets(P, field)
        # Day-two field: everyone met in rounds 10-15 (after the cut only players with 6+ wins after 9 remain).
        br = sum((mix.get((r, w), 0) for r in range(DAY2_ROUNDS, 15) for w in range(DAY2_WINS, r + 1)), np.zeros(K))
        br = br / br.sum()
        for c in CANDIDATES:
            i = OPP.index(c)
            d9 = record_dist(i, P, mix, field, 9); d15 = record_dist(i, P, mix, field, 15)
            res[c]['room'].append(float(field @ P[i])); res[c]['bracket'].append(float(br @ P[i]))
            res[c]['day2'].append(d9[6:].sum()); res[c]['r11'].append(d15[11:].sum()); res[c]['r12'].append(d15[12:].sum())
    out = {}
    r11 = np.array([res[c]['r11'] for c in CANDIDATES])
    best = np.argmax(r11, 0); regret = r11.max(0) - r11
    for k, c in enumerate(CANDIDATES):
        q = lambda v: [float(np.percentile(v, 10)), float(np.median(v)), float(np.percentile(v, 90))]
        out[c] = {key: q(res[c][key]) for key in res[c]}
        out[c]['best_share'] = float((best == k).mean()); out[c]['regret'] = float(regret[k].mean())
    return out

result = {'assumptions': {'discount': DISCOUNT, 'prior_strength': PRIOR, 'field_concentration': FIELD_CONC,
          'draws': DRAWS, 'players': PLAYERS, 'selesnya_aggro_row': SEL_ROW, 'other_neutral': OTHER_NEUTRAL, 'other_share': float(base[-1])},
          'cells_n': {c: {OPP[j]: int(N[OPP.index(c), j]) for j in range(K)} for c in CANDIDATES},
          'scenarios': {}}
for s in (0.0, 0.15, 0.30):
    result['scenarios'][str(s)] = run(s)
print(json.dumps(result, indent=1))
