#!/usr/bin/env python3
"""Build harness/card-trust/phase-standard.tsv: Phase's support for every
nonbasic card in the meta decks.

Usage: python3 -I harness/card-trust/build_phase.py PHASE_DIR   (from the repo root)
PHASE_DIR is a Phase checkout matching engine/phase where
./scripts/gen-card-data.sh has written client/public/coverage-data.json.

Statuses:
  supported    Phase reports the card fully supported and we changed nothing
  fixed        we changed engine/phase for it; the note names the test
  false-alarm  Phase's census flagged it, a runtime test shows it works, and
               we removed the census row
  gap          still not fully supported; the note says what is missing
fixed, false-alarm and gap notes come from OVERRIDES below. A card Phase
reports unsupported with no override is listed as gap with Phase's own reason.
"""
import json, sys, pathlib, collections

ROOT = pathlib.Path(__file__).resolve().parents[2]
DECKS = ROOT / "harness" / "decks" / "meta-2026-12-13"
BASICS = {"Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes"}
T = "crates/engine/tests/integration/"

OVERRIDES = {
    "The Theorist, Jace Beleren": ("false-alarm", T + "team_meta_the_theorist_bounce.rs"),
    "Spyglass Siren": ("false-alarm", T + "team_meta_triage.rs spyglass_siren_*"),
    "Nowhere to Run": ("false-alarm", T + "team_meta_triage.rs nowhere_to_run_*"),
    "Sunspine Lynx": ("fixed", "'Damage can't be prevented' on a permanent was a one-shot effect; now a static (CR 615.12). team_meta_triage.rs sunspine_lynx_*"),
    "The Ooze": ("fixed", "Mutagen count read the Ooze's counters instead of the creature that left. team_meta_triage.rs the_ooze_*"),
    "Pyrrhic Strike": ("fixed", "'choose both instead' allowed one mode; blight is now asked before modes, and not offered when both modes can't be chosen (CR 700.2, 601.2b). team_meta_triage.rs pyrrhic_strike_*"),
    "Captain Marvel, Earth's Protector": ("fixed", "power-up reduction only took off generic mana; colored mana in her cost now reduces colored mana (CR 702.193b, 118.7). team_meta_triage.rs captain_marvel_*"),
    "Case of the Uneaten Feast": ("fixed", "creature cards in the graveyard couldn't be cast after the Case was sacrificed (CR 611.2c). team_meta_triage.rs case_of_the_uneaten_feast_*"),
    "Petrified Hamlet": ("gap", "naming isn't limited to land names; any card name is accepted. Plays correctly if a land is named"),
    "Arachne, Psionic Weaver": ("gap", "'look at an opponent's hand' is done as a reveal; same result in two-player games"),
    "Seasoned Cryomancer": ("fixed", "the reflexive 'tap up to that many target creatures and stun them' after discarding wasn't parsed; 'that many' counts nonland discards (CR 603.12). team_meta_triage.rs seasoned_cryomancer_*"),
    "Uldaros Theorix": ("fixed", "'up to one card of each card type' was one card, and the copy cast wasn't parsed; now one per card type and free copies with total mana value 6 or less (CR 707.12, 608.2d). team_meta_triage.rs uldaros_theorix_*"),
    "Q, Stacking the Deck": ("fixed", "the granted 'create a copy of this card. You may cast the copy' ability wasn't parsed; now it lasts while the card is exiled, can be activated from exile, and casts the copy paying its mana cost (CR 707.12, 113.6b, 611.2a). team_meta_triage.rs q_stacking_the_deck_*"),
}


def deck_cards():
    decks = collections.defaultdict(set)
    for path in sorted(DECKS.glob("*.txt")):
        for line in path.read_text().splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            if line.lower().rstrip(":") in ("deck", "main", "maindeck", "sideboard"):
                continue
            _, name = line.split(" ", 1)
            if name not in BASICS:
                decks[name].add(path.stem)
    return decks


def main():
    phase = pathlib.Path(sys.argv[1])
    cov = json.loads((phase / "client/public/coverage-data.json").read_text())
    sup, why = {}, {}
    for c in cov["cards"]:
        n = c["card_name"].lower()
        sup[n] = sup.get(n, False) or c["supported"]
        if not c["supported"]:
            why[n] = "; ".join(g["handler"] for g in c.get("gap_details", []))

    def look(name):
        faces = name.lower().split(" // ")
        vals = [sup.get(f) for f in faces]
        if any(v is None for v in vals):
            return None, "no definition"
        return all(vals), "; ".join(why.get(f, "") for f in faces if why.get(f))

    rows, counts = [], collections.Counter()
    for name, decks in sorted(deck_cards().items()):
        ok, reason = look(name)
        if name in OVERRIDES:
            status, note = OVERRIDES[name]
            if status in ("fixed", "false-alarm") and not ok:
                status, note = "gap", f"expected supported after fix, Phase says: {reason}"
        elif ok:
            status, note = "supported", ""
        else:
            status, note = "gap", reason
        counts[status] += 1
        rows.append((name, status, note, " ".join(sorted(decks))))
    out = ROOT / "harness/card-trust/phase-standard.tsv"
    with out.open("w") as f:
        f.write("name\tstatus\tnote\tdecks\n")
        for r in rows:
            f.write("\t".join(r) + "\n")
    print(f"{out.relative_to(ROOT)}: {len(rows)} cards; " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())))


if __name__ == "__main__":
    main()
