"""Shared loading for the St. Louis analysis: outside matrix, shares, sim report."""
import json, re, os
import numpy as np

DECKS = ['4c-control','4c-sacrifice','azorius-control','azorius-momo','boros-momo','dimir-control',
         'dimir-midrange','dimir-reanimator','izzet-mission','izzet-prowess','izzet-spellementals',
         'jund-sacrifice','lifegain','mono-green-landfall','mono-red-aggro','selesnya-aggro','selesnya-landfall']
# Our deck file (MTGGoldfish name) -> MTGDecks archetype. Assumptions are listed in the write-up.
MAP = {'4c-control':'4 Color Control','4c-sacrifice':'Jund Biotech','azorius-control':'Azorius Control',
       'azorius-momo':'Azorius Momo','boros-momo':'Boros Pixie','dimir-control':'Dimir Control',
       'dimir-midrange':'Dimir Midrange','dimir-reanimator':'Dimir Uldaros','izzet-mission':'Izzet Mission',
       'izzet-prowess':'Izzet Prowess','izzet-spellementals':'Izzet Spellementals','jund-sacrifice':'Jund Biotech',
       'lifegain':'Orzhov Lifegain','mono-green-landfall':'Mono Green Landfall','mono-red-aggro':'Mono-Red Aggro',
       'selesnya-aggro':'Selesnya Gearhulk','selesnya-landfall':'Selesnya Landfall'}
NICE = {'4c-control':'4c Control','4c-sacrifice':'4c Sacrifice','azorius-control':'Azorius Control',
        'azorius-momo':'Azorius Momo','boros-momo':'Boros Pixie','dimir-control':'Dimir Control',
        'dimir-midrange':'Dimir Midrange','dimir-reanimator':'Dimir Reanimator','izzet-mission':'Izzet Mission',
        'izzet-prowess':'Izzet Prowess','izzet-spellementals':'Izzet Spellementals','jund-sacrifice':'Jund Sacrifice',
        'lifegain':'Lifegain','mono-green-landfall':'Mono-Green Landfall','mono-red-aggro':'Mono-Red Aggro',
        'selesnya-aggro':'Selesnya Michelangelo','selesnya-landfall':'Selesnya Landfall'}
CLASS = {'4c-control':'control','azorius-control':'control','dimir-control':'control','izzet-spellementals':'control',
         'izzet-mission':'control','dimir-midrange':'midrange','dimir-reanimator':'midrange','jund-sacrifice':'midrange',
         '4c-sacrifice':'midrange','lifegain':'midrange','azorius-momo':'creature','boros-momo':'creature',
         'mono-green-landfall':'creature','selesnya-landfall':'creature','selesnya-aggro':'creature',
         'mono-red-aggro':'creature','izzet-prowess':'creature'}
# The team's decks (kind "ours" in the workspace). 4c Control added 2026-12-14 (Dave); the section 2 runs in
# sim/results/2026-12-14-stlouis.md used the first six.
CANDIDATES = ['azorius-momo','dimir-midrange','dimir-control','mono-green-landfall','selesnya-landfall','selesnya-aggro','4c-control']
# EXTRA_CANDIDATES=4c-control,izzet-spellementals adds decks to the pick (2026-12-14 rerun).
CANDIDATES += [d for d in os.environ.get('EXTRA_CANDIDATES', '').split(',') if d and d not in CANDIDATES]

def load_outside(path):
    cols=None; rows={}
    for l in open(path):
        l=l.strip()
        if not l or l.startswith('#'): continue
        if l.startswith('COLUMNS:'): cols=l[8:].strip().split('|'); continue
        name,rest=l.split(':',1); ov,cells=rest.split(';')
        w,n=ov.strip().split('/'); vals=[]
        for c in cells.split():
            vals.append(None if c=='--' else (int(c.split('/')[0])/100, int(c.split('/')[1])))
        rows[name.strip()]={'overall':(int(w)/100,int(n.replace(',',''))),'cells':dict(zip(cols,vals))}
    return cols,rows

def outside_cell(rows, a, b):
    """Win count and n for archetype a vs b, pooling both directions when both rows exist (counts are
    the same matches seen from each side, so take the row with more matches rather than adding)."""
    best=None
    if a in rows and rows[a]['cells'].get(b): p,n=rows[a]['cells'][b]; best=(p*n,n)
    if b in rows and rows[b]['cells'].get(a):
        p,n=rows[b]['cells'][a]
        if best is None or n>best[1]: best=((1-p)*n,n)
    return best  # (wins, n) or None

def shares(deckdir):
    out={}
    for d in DECKS:
        t=open(os.path.join(deckdir,d+'.txt')).read()
        out[d]=float(re.search(r'Metagame share ([0-9.]+)%',t).group(1))/100
    return out

def load_sim(path):
    r=json.load(open(path)); m={}
    for s in r['studies']:
        a,b=s['a']['name'],s['b']['name']; w=s['matches']['w']; l=s['matches']['l']
        m[(a,b)]=(w,w+l); m[(b,a)]=(l,w+l)
    return r,m
