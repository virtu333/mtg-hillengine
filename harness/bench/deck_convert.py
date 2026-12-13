"""Convert a bake-off deck file (Deck / Sideboard sections of "<n> <name>")
into gorge's JSON deck and Forge's .dck.
usage: python3 -I deck_convert.py DECK.txt OUT.json OUT.dck"""
import json, os, sys

src, out_json, out_dck = sys.argv[1:4]
name = os.path.splitext(os.path.basename(src))[0]
main, side, cur = [], [], None
for line in open(src, encoding='utf-8'):
    l = line.strip()
    if not l or l.startswith('#'):
        continue
    if l.lower() == 'deck':
        cur = main; continue
    if l.lower() == 'sideboard':
        cur = side; continue
    n, card = l.split(' ', 1)
    (cur if cur is not None else main).append((int(n), card))
json.dump({'name': name, 'format': 'constructed',
           'cards': [{'name': c, 'count': n} for n, c in main],
           'sideboard': [{'name': c, 'count': n} for n, c in side]},
          open(out_json, 'w'), indent=1)
with open(out_dck, 'w') as f:
    f.write(f'[metadata]\nName={name}\n[Main]\n')
    f.writelines(f'{n} {c}\n' for n, c in main)
    f.write('[Sideboard]\n')
    f.writelines(f'{n} {c}\n' for n, c in side)
