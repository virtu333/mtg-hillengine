#!/usr/bin/env python3
"""Build harness/card-trust/phase-standard.tsv: Phase's support for every
nonbasic card in the decks the workspace seeds (workspace/seed/standard-meta.json).

Usage (from the repo root):
  python3 -I harness/card-trust/build_phase.py PHASE_DIR   rebuild the report
  python3 -I harness/card-trust/build_phase.py --check     fail if it is stale
PHASE_DIR is a Phase checkout matching engine/phase where
./scripts/gen-card-data.sh has written client/public/coverage-data.json.

The report records what it was built from in phase-standard.json: the
manifest id, a digest of the seeded deck files, the Phase version and a digest
of coverage-data.json. --check needs no Phase build: it re-reads the manifest
and fails when the deck digest has changed or a seeded card has no row.

Statuses:
  supported    Phase reports the card fully supported; we have not tested it
  checked      Phase reports it supported and our game test agrees
  fixed        we changed engine/phase for it; the note names the test
  false-alarm  Phase's census flagged it, a game test shows it works, and we
               removed the census row
  gap          still not fully supported; the note says what is missing
checked, fixed, false-alarm and gap notes come from OVERRIDES below. A card
Phase reports unsupported with no override is listed as gap with Phase's own
reason. The team column is "yes" when the card is in one of our decks (kind
"ours" in the manifest).
"""
import collections, hashlib, json, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "workspace" / "seed" / "standard-meta.json"
OUT = ROOT / "harness" / "card-trust" / "phase-standard.tsv"
META = ROOT / "harness" / "card-trust" / "phase-standard.json"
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
    "Petrified Hamlet": ("fixed", "naming accepted any card name; it now takes only a land card's name, the AI names lands, and the prompt says so (CR 201.4a). team_meta_triage.rs petrified_hamlet_*"),
    "Arachne, Psionic Weaver": ("false-alarm", T + "team_meta_triage.rs arachne_*"),
    "Seasoned Cryomancer": ("fixed", "the reflexive 'tap up to that many target creatures and stun them' after discarding wasn't parsed; 'that many' counts nonland discards (CR 603.12). team_meta_triage.rs seasoned_cryomancer_*"),
    "Uldaros Theorix": ("fixed", "'up to one card of each card type' was one card, and the copy cast wasn't parsed; now one per card type and free copies with total mana value 6 or less (CR 707.12, 608.2d). team_meta_triage.rs uldaros_theorix_*"),
    "Head of the Hunt": ("checked", "opposing creatures that would die are exiled and make a Wolf; ours still die. team_meta_triage.rs head_of_the_hunt_*"),
    "Malcolm, Alluring Scoundrel": ("fixed", "'you may cast the discarded card' had no referent, so accepting cast nothing; now casts the card the trigger discarded (CR 608.2c). team_meta_triage.rs malcolm_alluring_scoundrel_*"),
    "Enduring Innocence": ("false-alarm", T + "team_meta_triage.rs enduring_innocence_*"),
    "Storm, Windrider": ("false-alarm", T + "team_meta_triage.rs storm_windrider_*"),
    "Q, Stacking the Deck": ("fixed", "the granted 'create a copy of this card. You may cast the copy' ability wasn't parsed; now it lasts while the card is exiled, can be activated from exile, and casts the copy paying its mana cost (CR 707.12, 113.6b, 611.2a). team_meta_triage.rs q_stacking_the_deck_*"),
}




def load_manifest():
    manifest = json.loads(MANIFEST.read_text())
    digest = hashlib.sha256()
    decks = []
    for deck in sorted(manifest["decks"], key=lambda d: d["file"]):
        path = MANIFEST.parent / deck["file"]
        text = path.read_bytes()
        digest.update(deck["file"].encode() + b"\0" + deck["kind"].encode() + b"\0" + text + b"\0")
        decks.append((path.stem, deck["kind"] == "ours", text.decode()))
    return manifest["id"], digest.hexdigest(), decks


def deck_cards(decks):
    """name -> (deck stems, in a team deck)"""
    cards = collections.defaultdict(lambda: [set(), False])
    for stem, ours, text in decks:
        for line in text.splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            if line.lower().rstrip(":") in ("deck", "main", "maindeck", "sideboard"):
                continue
            _, name = line.split(" ", 1)
            if name not in BASICS:
                cards[name][0].add(stem)
                cards[name][1] |= ours
    return cards


def phase_version(phase):
    m = re.search(r'^version = "([^"]+)"', (phase / "Cargo.toml").read_text(), re.M)
    return m.group(1) if m else "unknown"


def build(phase):
    manifest_id, deck_digest, decks = load_manifest()
    cov_path = phase / "client/public/coverage-data.json"
    cov_bytes = cov_path.read_bytes()
    cov = json.loads(cov_bytes)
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

    rows, counts, team_counts = [], collections.Counter(), collections.Counter()
    for name, (stems, ours) in sorted(deck_cards(decks).items()):
        ok, reason = look(name)
        if name in OVERRIDES:
            status, note = OVERRIDES[name]
            if status in ("checked", "fixed", "false-alarm") and not ok:
                status, note = "gap", f"expected supported after {status}, Phase says: {reason}"
        elif ok:
            status, note = "supported", ""
        else:
            status, note = "gap", reason
        counts[status] += 1
        if ours:
            team_counts[status] += 1
        rows.append((name, status, "yes" if ours else "", note, " ".join(sorted(stems))))
    with OUT.open("w") as f:
        f.write("name\tstatus\tteam\tnote\tdecks\n")
        for r in rows:
            f.write("\t".join(r) + "\n")
    meta = {
        "manifest": str(MANIFEST.relative_to(ROOT)),
        "manifest_id": manifest_id,
        "deck_digest": deck_digest,
        "phase_version": phase_version(phase),
        "coverage_data_sha256": hashlib.sha256(cov_bytes).hexdigest(),
        "cards": len(rows),
        "status_counts": dict(sorted(counts.items())),
        "team_status_counts": dict(sorted(team_counts.items())),
    }
    META.write_text(json.dumps(meta, indent=2) + "\n")
    print(f"{OUT.relative_to(ROOT)}: {len(rows)} cards; " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())))


def check():
    """Exit 1 when the report no longer matches the seeded decks."""
    manifest_id, deck_digest, decks = load_manifest()
    problems = []
    if not META.exists() or not OUT.exists():
        problems.append("no report; run build_phase.py PHASE_DIR")
    else:
        meta = json.loads(META.read_text())
        if meta.get("manifest_id") != manifest_id or meta.get("deck_digest") != deck_digest:
            problems.append(
                f"seeded decks changed since the report was built "
                f"(report {meta.get('manifest_id')}, manifest {manifest_id})"
            )
        have = {line.split("\t", 1)[0] for line in OUT.read_text().splitlines()[1:]}
        missing = sorted(set(deck_cards(decks)) - have)
        if missing:
            problems.append(f"{len(missing)} seeded cards have no row: " + ", ".join(missing))
        unknown = [line.split("\t", 2)[1] for line in OUT.read_text().splitlines()[1:]]
        bad = sorted(set(unknown) - {"supported", "checked", "fixed", "false-alarm", "gap"})
        if bad:
            problems.append("unknown statuses: " + ", ".join(bad))
    if problems:
        print("phase-standard.tsv is stale:\n  " + "\n  ".join(problems), file=sys.stderr)
        print("Rebuild: python3 -I harness/card-trust/build_phase.py PHASE_DIR", file=sys.stderr)
        sys.exit(1)
    print(f"phase-standard.tsv matches {manifest_id}")


def main():
    if sys.argv[1:] == ["--check"]:
        check()
    elif len(sys.argv) == 2:
        build(pathlib.Path(sys.argv[1]))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
