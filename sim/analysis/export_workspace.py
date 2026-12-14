"""Write the outside matrix plus the deck pick as a workspace outside report (seed/results/)."""
import sys, json
from common import *
OUT, PICKDIR, DEST = sys.argv[1], sys.argv[2], sys.argv[3]
cols, rows = load_outside(OUT)
cells = []
for i, a in enumerate(DECKS):
    for b in DECKS[i + 1:]:
        if MAP[a] == MAP[b]: continue
        x = outside_cell(rows, MAP[a], MAP[b])
        if x: cells.append({'a': NICE[a], 'b': NICE[b], 'wins': round(x[0]), 'n': x[1]})
overall = [{'deck': NICE[d], 'wins': round(rows[MAP[d]]['overall'][0] * rows[MAP[d]]['overall'][1]), 'n': rows[MAP[d]]['overall'][1]} for d in DECKS]
P = lambda f: json.load(open(f'{PICKDIR}/{f}'))['scenarios']
g, n, m = P('pick-gearhulk.json'), P('pick-gearhulk-otherneutral.json'), P('pick-michelangelo.json')
def sc(name, s):
    return {'name': name, 'rows': [{'deck': NICE[c], 'room': v['room'], 'bracket': v['bracket'], 'day2': v['day2'], 'r11': v['r11'], 'bestShare': v['best_share']} for c, v in s.items()]}
scen = [sc("Today's field", g['0.0']), sc('15% of the room moves to the best three decks', g['0.15']),
        sc('30% of the room moves to the best three decks', g['0.3']),
        sc('Smaller decks (18% of the room) treated as even', n['0.0']),
        sc('Selesnya Michelangelo from its own 78 matches', m['0.0'])]
rep = {
  'id': 'mtgdecks-standard-60d-2026-12-14', 'source': 'MTGDecks', 'url': 'https://mtgdecks.net/Standard/winrates',
  'window': 'all events, 2026-10-15 to 2026-12-14', 'fetchedAt': '2026-12-14T05:22:00Z',
  'label': 'Outside data, average pilots and lists. Exploratory',
  'note': ("Shares in the Field column are MTGGoldfish's, 2026-12-14. Cells are read off MTGDecks' rounded percentages. "
           "Jund Sacrifice and 4c Sacrifice both read as Jund Biotech; Dimir Reanimator as Dimir Uldaros; "
           "Selesnya Michelangelo as Selesnya Gearhulk (521 matches), since MTGDecks' own Selesnya Michelangelo has only 78.\n"
           "St. Louis pick: 600 draws. Each cell is a beta draw from the counts at half weight, shrunk toward 50% by 10 pseudo-matches; "
           "the field is drawn around today's shares, the 18% not listed plays like MTGDecks' smaller decks. A 1,024-player Swiss event is played "
           "for each draw to find the day-two field. Day two = 6 wins in 9 rounds; 11 wins in 15 is roughly the Pro Tour invite line (top 32), "
           "assuming St. Louis copies the 2026 SCG Regional Championship structure. Draws ignored. Ranges are 10th to 90th percentile. "
           "'Best' = share of draws where the deck had the highest chance of 11 wins."),
  'archetypes': {NICE[d]: MAP[d] for d in DECKS},
  'cells': cells, 'overall': overall,
  'pick': {'title': 'St. Louis pick', 'scenarios': scen},
}
json.dump(rep, open(DEST, 'w'), indent=1)
print(len(cells), 'cells')
