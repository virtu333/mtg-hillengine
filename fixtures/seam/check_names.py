#!/usr/bin/env python3
"""Check harness/card-trust/build_phase.py's name folding against card-names.tsv.

Run from anywhere: python3 -I fixtures/seam/check_names.py
"""
import pathlib, sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent / "harness" / "card-trust"))
from build_phase import fold  # noqa: E402

bad = []
rows = [l.split("\t") for l in (HERE / "card-names.tsv").read_text(encoding="utf-8").splitlines() if l and not l.startswith("#")]
head, rows = rows[0], rows[1:]
col = head.index("harness_fold")
for r in rows:
    got = "same" if fold(r[0]) == fold(r[1]) else "different"
    if got != r[col]:
        bad.append(f"{r[0]!r} vs {r[1]!r}: fold says {got}, the fixture {r[col]}")
print("\n".join(bad) or f"{len(rows)} name pairs agree with harness_fold")
sys.exit(1 if bad else 0)
