"""Compare two trees of Forge-syntax card scripts file by file.

Used to test a "clean-room" claim: if scripts were written independently,
lines other than the Oracle text should rarely match the other tree exactly.

usage: python3 -I compare_scripts.py CANDIDATE_DIR REFERENCE_DIR [--sample N]
Prints overall stats and a JSON summary on the last line.
"""
import difflib, json, os, random, re, sys

def load(root):
    out = {}
    for d, _, files in os.walk(root):
        for f in files:
            if f.endswith('.txt'):
                rel = os.path.relpath(os.path.join(d, f), root)
                out[os.path.basename(rel)] = os.path.join(d, f)
    return out

def norm_lines(path):
    text = open(path, encoding='utf-8', errors='replace').read()
    name = re.search(r'^Name:(.*)$', text, re.M)
    name = name.group(1).strip() if name else ''
    lines = []
    for ln in text.splitlines():
        ln = ln.strip()
        if not ln or ln.startswith('Oracle:') or ln.startswith('#'):
            continue  # Oracle text is public data and expected to match
        if name:
            ln = ln.replace(name, 'CARDNAME')
        lines.append(re.sub(r'\s+', ' ', ln))
    return lines

def main():
    cand, ref = load(sys.argv[1]), load(sys.argv[2])
    common = sorted(set(cand) & set(ref))
    if '--sample' in sys.argv:
        n = int(sys.argv[sys.argv.index('--sample') + 1])
        random.Random(0).shuffle(common)
        common = common[:n]
    identical = 0
    line_match = line_total = 0
    ratios = []
    for f in common:
        a, b = norm_lines(cand[f]), norm_lines(ref[f])
        if a == b:
            identical += 1
        bset = set(b)
        line_match += sum(1 for x in a if x in bset)
        line_total += len(a)
        ratios.append(difflib.SequenceMatcher(None, a, b).ratio())
    ratios.sort()
    res = {
        'candidate_files': len(cand), 'reference_files': len(ref),
        'compared': len(common),
        'identical_after_normalizing': identical,
        'identical_share': round(identical / max(1, len(common)), 4),
        'non_oracle_lines_found_verbatim_in_reference': round(line_match / max(1, line_total), 4),
        'median_similarity': round(ratios[len(ratios) // 2], 4) if ratios else None,
    }
    for k, v in res.items():
        print(f'{k}: {v}')
    print(json.dumps(res))

if __name__ == '__main__':
    main()
