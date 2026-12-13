"""Card coverage of a name list across engine checkouts.

usage: python3 -I coverage.py NAMES.txt ENG_DIR
ENG_DIR holds checkouts named Antikythera, SA-engine, forge, mage (any may be
missing). NAMES.txt is one card name per line; '#' lines are ignored.

What "covered" means differs by engine, and this script only checks the
first level for each:
  Antikythera  a .card file declares the name (the engine refuses decks with
               cards it lacks, so presence means it compiled at build time)
  SA-engine    a Forge-syntax script declares the name
  Forge        a script declares the name
  XMage        a set class registers the name (XMage lists only implemented
               cards in set classes)
gorge and Phase need their own tools (see harness/gorge and the README).
Names are compared by front face, ASCII-folded, case-insensitive.
"""
import os, re, sys, unicodedata

def norm(s):
    s = s.split(' // ')[0].strip()
    s = unicodedata.normalize('NFKD', s).encode('ascii', 'ignore').decode()
    s = s.replace(' . . .', '...').replace('\\"', '"').lower()
    return re.sub(r'\s+', ' ', s)

def walk(root, ext):
    for d, _, fs in os.walk(root):
        for f in fs:
            if f.endswith(ext):
                yield os.path.join(d, f)

def names_by_regex(root, ext, rx):
    out = set()
    for p in walk(root, ext):
        for m in re.finditer(rx, open(p, encoding='utf-8', errors='replace').read(), re.M):
            out.add(norm(m.group(1)))
    return out

ENGINES = {
    'Antikythera': ('Antikythera/cards', '.card', r'^card "((?:[^"\\]|\\.)*)"'),
    'SA-engine': ('SA-engine/cards/cardsfolder', '.txt', r'^Name:(.*)$'),
    'Forge': ('forge/forge-gui/res/cardsfolder', '.txt', r'^Name:(.*)$'),
    'XMage': ('mage/Mage.Sets/src/mage/sets', '.java', r'SetCardInfo\("((?:[^"\\]|\\.)*)"'),
}

def main():
    names = [l.strip() for l in open(sys.argv[1], encoding='utf-8') if l.strip() and not l.startswith('#')]
    eng = sys.argv[2]
    for label, (sub, ext, rx) in ENGINES.items():
        root = os.path.join(eng, sub)
        if not os.path.isdir(root):
            print(f'{label}: not checked out'); continue
        have = names_by_regex(root, ext, rx)
        missing = [n for n in names if norm(n) not in have]
        pct = 100 * (len(names) - len(missing)) / len(names)
        print(f'{label}: {len(names) - len(missing)}/{len(names)} ({pct:.1f}%)')
        for n in missing[:200]:
            print(f'  missing: {n}')

if __name__ == '__main__':
    main()
