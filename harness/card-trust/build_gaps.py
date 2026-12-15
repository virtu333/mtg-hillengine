#!/usr/bin/env python3
"""Build workspace/seed/card-gaps.json: the cards the game client may not play
right, for the workspace's "may not work right in games" line.

Usage (from the repo root):
  python3 -I harness/card-trust/build_gaps.py PHASE_DIR
PHASE_DIR is a Phase checkout matching engine/phase where
./scripts/gen-card-data.sh has written client/public/card-data.json and
coverage-data.json (the same inputs as build_phase.py).

A row is a face Phase's coverage report marks unsupported whose card is legal
in a format teammates can play (Standard, Pioneer, Modern). Keys are face
names in lower case, so a two-faced card is found by either face; the value is
a short reason: plain words for the seeded meta decks' cards (PLAIN), else
the rules text Phase doesn't handle (its first gap that isn't only a parse
warning). Cards Phase has no definition for are left out: the game refuses
those decks outright.
"""
import hashlib, json, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "workspace" / "seed" / "card-gaps.json"
FORMATS = ("standard", "pioneer", "modern")
MAX_WHY = 240
# Plain words for cards in the seeded meta decks. Used only while Phase still marks the card
# unsupported; every other card gets Phase's own gap text.
PLAIN = {
    "wish": "Playing a card from outside the game is not supported yet.",
    "atraxa, grand unifier": "Part of its text is not supported yet.",
    "planar genesis": "Taking a card when you put no land onto the battlefield is not supported yet.",
    "damping sphere": "Its limit on lands that make more than one mana is not supported yet.",
    "sanctum prelate": "Choosing a number for it is not supported yet.",
    "surgical extraction": "It may pick the wrong card.",
    "the wandering minstrel": "Part of its text is not supported yet.",
}

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from build_phase import phase_tree, phase_version  # noqa: E402


def reason(card):
    gaps = card.get("gap_details") or []
    real = [g for g in gaps if not g.get("handler", "").startswith("ParseWarning")] or gaps
    text = (real[0].get("source_text") or "").strip() if real else ""
    text = re.sub(r"^\[warning:[^\]]*\]\s*", "", text)
    if not text:
        text = (card.get("oracle_text") or "").strip().split("\n")[0]
    if len(text) > MAX_WHY:
        text = text[: MAX_WHY - 1].rstrip() + "…"
    return f"Not supported yet: “{text}”" if text else "Part of its text is not supported yet."


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    phase = pathlib.Path(sys.argv[1])
    cov_bytes = (phase / "client/public/coverage-data.json").read_bytes()
    card_bytes = (phase / "client/public/card-data.json").read_bytes()
    legal = {}
    for key, card in json.loads(card_bytes).items():
        l = card.get("legalities", {})
        for n in (card.get("name", ""), key):
            if n:
                legal.setdefault(n.lower(), l)
    cards = {}
    for c in json.loads(cov_bytes)["cards"]:
        if c["supported"]:
            continue
        name = c["card_name"].lower()
        if not any(legal.get(name, {}).get(f) == "legal" for f in FORMATS):
            continue
        cards.setdefault(name, PLAIN.get(name) or reason(c))
    out = {
        "built": {
            "phase_version": phase_version(phase),
            "phase_tree": phase_tree() or "unknown",
            "coverage_data_sha256": hashlib.sha256(cov_bytes).hexdigest(),
        },
        "cards": dict(sorted(cards.items())),
    }
    OUT.write_text(json.dumps(out, indent=0, ensure_ascii=False) + "\n")
    print(f"{OUT.relative_to(ROOT)}: {len(cards)} cards")


if __name__ == "__main__":
    main()
