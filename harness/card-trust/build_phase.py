#!/usr/bin/env python3
"""Build the Phase card reports: Phase's support for every nonbasic card in a
format's deck manifest.

Usage (from the repo root):
  python3 -I harness/card-trust/build_phase.py PHASE_DIR                  rebuild every format
  python3 -I harness/card-trust/build_phase.py --format modern PHASE_DIR  rebuild one format
  python3 -I harness/card-trust/build_phase.py --check [--format F]       fail if a report is stale
PHASE_DIR is a Phase checkout matching engine/phase where
./scripts/gen-card-data.sh has written client/public/card-data.json and
coverage-data.json.

Formats (FORMATS below) each name a manifest in the workspace seed shape
({"id", "decks": [{"name", "kind", "file", ...}]}, deck files relative to the
manifest) and a report name. Standard reads workspace/seed/standard-meta.json,
the decks the workspace seeds. Modern reads workspace/seed/modern-meta.json,
the gauntlet that harness/gauntlet/fetch_modern.py refreshes (the workspace
does not seed it yet).

Each report is a TSV (phase-<format>.tsv) and a JSON record of what it was
built from (phase-<format>.json): the manifest id, a digest of its deck files,
the Phase version, the engine/phase git tree it was built from, the MTGJSON
version, and digests of card-data.json and coverage-data.json. --check needs no
Phase build: it re-reads the manifests and fails when a deck digest has
changed, a deck file no longer matches the manifest's listSha256 (when the
manifest records one), a manifest card has no row, or a status is unknown. It warns (without
failing) when engine/phase has changed since the report was built.

TSV columns:
  name     the card as the deck lists it
  status   supported    Phase reports every face supported; we have not tested it
           checked      Phase reports it supported and our game test agrees
           fixed        we changed engine/phase for it; the note names the test
           false-alarm  Phase's census flagged it, a game test shows it works,
                        and we removed the census row
           gap          not fully supported; the note says what is missing
           unknown      Phase has no definition for a face
  team     "yes" when the card is in one of our decks (kind "ours")
  note     for checked/fixed/false-alarm/gap from OVERRIDES; otherwise Phase's
           own gap handlers, prefixed "census <class>:" when the face has a row
           in crates/phase-ast/data/confirmed-misparses.toml
  decks    deck file stems; ":sb" marks a deck that has it only in the sideboard
  copies   main+sideboard copies across the manifest
  legal    the card's legality in the format, from Phase's card data
  wave     the earliest manifest wave that uses the card (blank if unset)
  sim      Antikythera (simulation engine): "declared" when
           engine/antikythera/cards has the card, else "missing". Shown for
           visibility only; it does not change status.
"""
import collections, hashlib, json, pathlib, re, subprocess, sys, unicodedata

ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = ROOT / "harness" / "card-trust"
BASICS = {"Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes",
          "Snow-Covered Plains", "Snow-Covered Island", "Snow-Covered Swamp",
          "Snow-Covered Mountain", "Snow-Covered Forest", "Snow-Covered Wastes"}
STATUSES = {"supported", "checked", "fixed", "false-alarm", "gap", "unknown"}
T = "crates/engine/tests/integration/"

FORMATS = {
    "standard": {"manifest": "workspace/seed/standard-meta.json", "report": "phase-standard"},
    "modern": {"manifest": "workspace/seed/modern-meta.json", "report": "phase-modern"},
}

# One table for every format: an engine fix or a test holds wherever the card is legal.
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
    # Modern gauntlet (workspace/seed/modern-meta.json)
    "Galvanic Discharge": ("fixed", "dealt its damage to itself: 'that permanent' after the energy clauses bound to the damage source instead of the chosen target (CR 608.2c). modern_meta_triage.rs galvanic_discharge_*; parser test self_named_damage_with_anaphoric_recipient_binds_to_prior_target"),
    "Harnessed Lightning": ("fixed", "same fix as Galvanic Discharge (CR 608.2c). parser test self_named_damage_with_anaphoric_recipient_binds_to_prior_target"),
    "Judge Unworthy": ("fixed", "same fix as Galvanic Discharge: 'that creature' after scry and reveal is the chosen creature (CR 608.2c). parser test self_named_damage_with_anaphoric_recipient_binds_to_prior_target"),
    "Sanctifier en-Vec": ("fixed", "the graveyard redirect dropped 'black or red' and exiled every card; now black or red permanents, spells and cards not on the battlefield only (CR 614.1a, 105.2). modern_meta_triage.rs sanctifier_*"),
    "Violent Urge": ("false-alarm", T + "modern_meta_triage.rs violent_urge_*"),
    "Ob Nixilis, the Adversary": ("false-alarm", T + "modern_meta_triage.rs ob_nixilis_*"),
    "Nethergoyf": ("fixed", "escape's 'exile any number of other cards with four or more card types among them' wasn't paid; the exile cost now measures distinct card types of the chosen set (CR 702.138a, 205.2a). modern_meta_triage.rs nethergoyf_*"),
    "Obsidian Charmaw": ("fixed", "'each land your opponents control that could produce {C}' dropped the qualifier and the reduction didn't parse; new filter for what a land could produce (CR 106.7, 601.2f). modern_meta_triage.rs obsidian_charmaw_*"),
    "Break the Ice": ("fixed", "'land that is snow or could produce {C}' targeted snow lands only (CR 106.7). modern_meta_triage.rs break_the_ice_*"),
    # Matchup interaction tests for the St. Louis candidates (team_matchup_*.rs,
    # docs/phase-matchup-tests.md). "checked": the card's part in a tested
    # interaction behaves as its Oracle text and rulings say.
    "Kaito, Bane of Nightmares": ("fixed", "while a creature on his controller's turn (under Tishana's Tidebinder) his loyalty abilities were refused; a loyalty ability belongs to any permanent (CR 606.3). " + T + "team_matchup_kaito.rs m01-m04, m25, m26"),
    "Tishana's Tidebinder": ("fixed", "its enters trigger was offered itself as a target (CR 115.5). " + T + "team_matchup_kaito.rs m03, m25, m31; stack_ability_self_target.rs"),
    "Day of Black Sun": ("fixed", "destroyed nothing: 'destroy those creatures' now reads the creatures that lost their abilities (CR 608.2c). " + T + "team_matchup_landfall.rs m34"),
    "Deadly Cover-Up": ("fixed", "couldn't be cast unless an opponent had a card in their graveyard: the exiled card is now chosen on resolution, not targeted (CR 115.10a, 608.2d). " + T + "team_matchup_kaito.rs m04, team_matchup_landfall.rs m32"),
    "Avatar's Wrath": ("fixed", "with no creature chosen it airbent nothing; 'up to one' may choose none and every other creature is still airbent (CR 115.6). " + T + "team_matchup_momo.rs m38"),
    "Clarion Conqueror": ("fixed", "also stopped abilities of cards in graveyards and hands (ninjutsu, flashback-style activations); it stops battlefield permanents only (CR 109.2). " + T + "team_matchup_momo.rs m47"),
    "Surrak, Elusive Hunter": ("fixed", "never drew when an opponent targeted a creature spell we control; 'a creature spell' now means the spell on the stack (CR 109.2b). " + T + "team_matchup_michelangelo.rs m17"),
    "Tablet of Discovery": ("fixed", "automatic payment never used its {R}{R} ability; it now does where that mana can be spent (CR 106.6, 601.2g). " + T + "team_matchup_dimir_control.rs m23, m45"),
    "Springleaf Drum": ("fixed", "automatic payment never activated it; it now taps a creature the payment doesn't need (CR 601.2g, 118.3). " + T + "team_matchup_momo.rs m24; auto_payment_mana_ability_choices.rs"),
    "Seam Rip": ("fixed", "a creature returning from its exile with 0 toughness survived until the next action; state-based actions now run again before priority (CR 704.3). " + T + "team_matchup_michelangelo.rs m44"),
    "Great Hall of the Biblioplex": ("fixed", "undoing its pay-1-life mana ability during a manual payment left the life paid; the undo now gives back the life, the tap and the mana, unless a trigger saw the payment (CR 733.1, 119.4). team_matchup_dimir_control.rs m23; team_mana_undo_life.rs"),
    "Starting Town": ("fixed", "undoing its pay-1-life mana ability during a manual payment left the life paid; the undo now gives back the life, the tap and the mana, unless a trigger saw the payment (CR 733.1, 119.4). team_mana_undo_life.rs"),
    "Enduring Curiosity": ("checked", T + "team_matchup_kaito.rs m01, m05, m06"),
    "Floodpits Drowner": ("checked", T + "team_matchup_kaito.rs m26"),
    "Momo, Friendly Flier": ("checked", T + "team_matchup_momo.rs m07, m08"),
    "Sage of the Skies": ("checked", T + "team_matchup_momo.rs m08, m24"),
    "Daydream": ("checked", T + "team_matchup_momo.rs m09, m37"),
    "Quantum Riddler": ("checked", T + "team_matchup_momo.rs m10; team_matchup_dimir_control.rs m27"),
    "Practiced Offense": ("checked", T + "team_matchup_momo.rs m36; team_matchup_michelangelo.rs m42"),
    "Nurturing Pixie": ("checked", T + "team_matchup_momo.rs m37"),
    "Rest in Peace": ("checked", T + "team_matchup_momo.rs m39"),
    "Fabled Passage": ("checked", T + "team_matchup_landfall.rs m11, m12, m14; team_matchup_kaito.rs m31"),
    "Icetill Explorer": ("checked", T + "team_matchup_landfall.rs m12, m48"),
    "Earthbender Ascension": ("checked", T + "team_matchup_landfall.rs m13"),
    "Mossborn Hydra": ("checked", T + "team_matchup_landfall.rs m13, m33"),
    "Ba Sing Se": ("checked", T + "team_matchup_landfall.rs m14, m15"),
    "Wan Shi Tong, Librarian": ("checked", T + "team_matchup_landfall.rs m32"),
    "Mightform Harmonizer": ("checked", T + "team_matchup_landfall.rs m33"),
    "Sapling Nursery": ("checked", T + "team_matchup_landfall.rs m34"),
    "Carnivorous Cultivator": ("checked", T + "team_matchup_landfall.rs m48; team_matchup_momo.rs m38"),
    "Michelangelo, Weirdness to 11": ("checked", T + "team_matchup_michelangelo.rs m16, m40, m41, m42"),
    "Ouroboroid": ("checked", T + "team_matchup_michelangelo.rs m16, m40"),
    "Pawpatch Recruit": ("checked", T + "team_matchup_michelangelo.rs m17"),
    "Doorkeeper Thrull": ("checked", T + "team_matchup_michelangelo.rs m18; team_matchup_dimir_control.rs m20"),
    "Karn, Argent Defender": ("checked", T + "team_matchup_michelangelo.rs m18"),
    "Torpor Orb": ("checked", T + "team_matchup_michelangelo.rs m18; team_matchup_dimir_control.rs m20"),
    "Guiding Hydra": ("checked", T + "team_matchup_michelangelo.rs m40"),
    "Ambitious Augmenter": ("checked", T + "team_matchup_michelangelo.rs m41"),
    "Bejeweled Warg": ("checked", T + "team_matchup_michelangelo.rs m42"),
    "Brightglass Gearhulk": ("checked", T + "team_matchup_michelangelo.rs m43"),
    "Sheltered by Ghosts": ("checked", T + "team_matchup_michelangelo.rs m44"),
    "Meltstrider's Resolve": ("checked", T + "team_matchup_michelangelo.rs m49"),
    "Sunderflock": ("checked", T + "team_matchup_michelangelo.rs m50"),
    "Superior Spider-Man": ("checked", T + "team_matchup_dimir_control.rs m19"),
    "Deceit": ("checked", T + "team_matchup_dimir_control.rs m19, m20, m29"),
    "Spell Snare": ("checked", T + "team_matchup_dimir_control.rs m21; team_matchup_momo.rs m08"),
    "Disdainful Stroke": ("checked", T + "team_matchup_dimir_control.rs m21"),
    "No More Lies": ("checked", T + "team_matchup_dimir_control.rs m22; team_matchup_momo.rs m08"),
    "Stock Up": ("checked", T + "team_matchup_dimir_control.rs m23, m45"),
    "Salt Vampire": ("checked", T + "team_matchup_dimir_control.rs m27"),
    "Requiting Hex": ("checked", T + "team_matchup_dimir_control.rs m28"),
    "Three Steps Ahead": ("checked", T + "team_matchup_dimir_control.rs m29"),
    "We Say Thee Nay!": ("checked", T + "team_matchup_dimir_control.rs m45"),
    "Cavern of Souls": ("checked", T + "team_matchup_dimir_control.rs m46"),
}


def fold(name):
    """lower case without accents: deck sites write "Khazad-dum" for "Khazad-dûm"."""
    return "".join(ch for ch in unicodedata.normalize("NFKD", name.lower()) if not unicodedata.combining(ch))


def report_paths(fmt):
    name = FORMATS[fmt]["report"]
    return HERE / f"{name}.tsv", HERE / f"{name}.json"


def load_manifest(fmt):
    """-> (manifest id, deck digest, [(stem, ours, wave, text)])"""
    path = ROOT / FORMATS[fmt]["manifest"]
    manifest = json.loads(path.read_text())
    if manifest.get("format", fmt) != fmt:
        sys.exit(f"{path}: format is {manifest['format']!r}, expected {fmt!r}")
    digest = hashlib.sha256()
    decks = []
    for deck in sorted(manifest["decks"], key=lambda d: d["file"]):
        deck_path = path.parent / deck["file"]
        text = deck_path.read_bytes()
        digest.update(deck["file"].encode() + b"\0" + deck["kind"].encode() + b"\0" + text + b"\0")
        decks.append((deck_path.stem, deck["kind"] == "ours", deck.get("wave"), text.decode()))
    return manifest["id"], digest.hexdigest(), decks


def deck_cards(decks):
    """name -> {"stems": {stem: in main}, "ours", "main", "side", "wave"}"""
    cards = {}
    for stem, ours, wave, text in decks:
        side = False
        for line in text.splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            head = line.lower().rstrip(":")
            if head in ("deck", "main", "maindeck", "sideboard"):
                side = head == "sideboard"
                continue
            n, name = line.split(" ", 1)
            if name in BASICS:
                continue
            c = cards.setdefault(name, {"stems": {}, "ours": False, "main": 0, "side": 0, "wave": None})
            c["stems"][stem] = c["stems"].get(stem, False) or not side
            c["ours"] |= ours
            c["side" if side else "main"] += int(n.rstrip("xX"))
            if wave is not None and (c["wave"] is None or wave < c["wave"]):
                c["wave"] = wave
    return cards


def census(phase):
    """face key (lower case) -> census class, from confirmed-misparses.toml"""
    text = (phase / "crates/phase-ast/data/confirmed-misparses.toml").read_text()
    return {m.group(1).replace('\\"', '"'): m.group(2)
            for m in re.finditer(r'\{ key = "((?:[^"\\]|\\.)*)", class = "(\w+)"', text)}


def antikythera_names():
    names = set()
    for path in (ROOT / "engine/antikythera/cards").rglob("*.card"):
        with path.open() as f:
            m = re.match(r'card "(.*)" \{', f.readline())
        if m:
            names.add(fold(m.group(1)))
            names.update(fold(m.group(1)).split(" // "))
    return names


def phase_version(phase):
    m = re.search(r'^version = "([^"]+)"', (phase / "Cargo.toml").read_text(), re.M)
    return m.group(1) if m else "unknown"


def phase_tree():
    """git tree id of engine/phase at HEAD, with "-dirty" if the work tree differs."""
    def git(*args):
        return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)
    tree = git("rev-parse", "HEAD:engine/phase")
    if tree.returncode:
        return None
    dirty = git("status", "--porcelain", "--untracked-files=no", "--", "engine/phase").stdout.strip()
    return tree.stdout.strip() + ("-dirty" if dirty else "")


def mtgjson_version(phase):
    try:
        meta = json.loads((phase / "data/mtgjson/Meta.json").read_text())
        return meta.get("data", meta).get("version")
    except (OSError, ValueError, AttributeError):
        return None


class PhaseData:
    """What Phase's generated data says about each face."""

    def __init__(self, phase):
        self.cov_bytes = (phase / "client/public/coverage-data.json").read_bytes()
        self.card_bytes = (phase / "client/public/card-data.json").read_bytes()
        self.sup, self.why = {}, {}
        for c in json.loads(self.cov_bytes)["cards"]:
            n = fold(c["card_name"])
            self.sup[n] = self.sup.get(n, False) or c["supported"]
            if not c["supported"]:
                self.why[n] = "; ".join(g["handler"] for g in c.get("gap_details", []))
        # every face of a card, keyed by any face name, and legality by face.
        # Transform, MDFC and adventure faces are separate records sharing
        # scryfall_oracle_id, so a card's faces include its oracle-id group.
        # Some face records are keyed "name [oracle id]" and reuse a real
        # card's name (a "Lightning Bolt" face of Emeritus of Conflict): a
        # name that is another oracle id's own key never joins a group, and a
        # record's own key always wins over another record's face name.
        cards = json.loads(self.card_bytes)
        oracle_of_key = {fold(key): card.get("scryfall_oracle_id") for key, card in cards.items()}
        by_oracle = collections.defaultdict(list)
        for card in cards.values():
            if card.get("scryfall_oracle_id"):
                by_oracle[card["scryfall_oracle_id"]].append(fold(card["name"]))
        entries = []
        for key, card in cards.items():
            oracle = card.get("scryfall_oracle_id")
            names = [fold(f["name"]) for f in card.get("faces", [])] or [fold(card["name"])]
            for n in by_oracle.get(oracle, []) if oracle else []:
                if n not in names and oracle_of_key.get(n, oracle) == oracle:
                    names.append(n)
            entries.append((fold(key), names, card.get("legalities", {})))
        self.faces, self.legal = {}, {}
        for key, names, legal in entries:
            self.faces[key], self.legal[key] = names, legal
        for key, names, legal in entries:
            for n in names:
                self.faces.setdefault(n, names)
                self.legal.setdefault(n, legal)
        self.census = {fold(k): v for k, v in census(phase).items()}

    def look(self, name):
        """-> (supported True/False/None, Phase's reason, legality dict)"""
        lname = fold(name)
        faces = self.faces.get(lname) or self.faces.get(lname.split(" // ")[0]) or lname.split(" // ")
        vals = [self.sup.get(f) for f in faces]
        legal = self.legal.get(lname) or self.legal.get(faces[0]) or {}
        if any(v is None for v in vals):
            return None, "no definition", legal
        notes = []
        for f in faces:
            if f in self.census:
                notes.append(f"census {self.census[f]}: {self.why.get(f, '')}".rstrip(": "))
            elif self.why.get(f):
                notes.append(self.why[f])
        return all(vals), "; ".join(notes), legal


def build(fmt, phase, data, sim_names):
    manifest_id, deck_digest, decks = load_manifest(fmt)
    out, meta_path = report_paths(fmt)
    rows, counts, team_counts = [], collections.Counter(), collections.Counter()
    for name, c in sorted(deck_cards(decks).items()):
        ok, reason, legal = data.look(name)
        if name in OVERRIDES:
            status, note = OVERRIDES[name]
            if status in ("checked", "fixed", "false-alarm") and not ok:
                status, note = "gap", f"expected supported after {status}, Phase says: {reason}"
        elif ok is None:
            status, note = "unknown", reason
        elif ok:
            status, note = "supported", ""
        else:
            status, note = "gap", reason
        counts[status] += 1
        if c["ours"]:
            team_counts[status] += 1
        stems = " ".join(s if main else s + ":sb" for s, main in sorted(c["stems"].items()))
        sim = "declared" if all(f in sim_names for f in fold(name).split(" // ")) or fold(name) in sim_names else "missing"
        rows.append((name, status, "yes" if c["ours"] else "", note, stems,
                     f"{c['main']}+{c['side']}", legal.get(fmt, "unknown").lower(),
                     "" if c["wave"] is None else str(c["wave"]), sim))
    with out.open("w") as f:
        f.write("name\tstatus\tteam\tnote\tdecks\tcopies\tlegal\twave\tsim\n")
        for r in rows:
            f.write("\t".join(r) + "\n")
    meta = {
        "format": fmt,
        "manifest": FORMATS[fmt]["manifest"],
        "manifest_id": manifest_id,
        "deck_digest": deck_digest,
        "phase_version": phase_version(phase),
        "phase_tree": phase_tree(),
        "mtgjson_version": mtgjson_version(phase),
        "card_data_sha256": hashlib.sha256(data.card_bytes).hexdigest(),
        "coverage_data_sha256": hashlib.sha256(data.cov_bytes).hexdigest(),
        "cards": len(rows),
        "status_counts": dict(sorted(counts.items())),
        "team_status_counts": dict(sorted(team_counts.items())),
        "not_legal": sorted(r[0] for r in rows if r[6] != "legal"),
        "sim_missing": sorted(r[0] for r in rows if r[8] == "missing"),
    }
    meta_path.write_text(json.dumps(meta, indent=2, ensure_ascii=False) + "\n")
    print(f"{out.relative_to(ROOT)}: {len(rows)} cards; " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())))


def check(fmt):
    """-> list of problems with fmt's report"""
    manifest_id, deck_digest, decks = load_manifest(fmt)
    out, meta_path = report_paths(fmt)
    if not meta_path.exists() or not out.exists():
        return ["no report; run build_phase.py PHASE_DIR"]
    problems = []
    manifest_path = ROOT / FORMATS[fmt]["manifest"]
    for deck in json.loads(manifest_path.read_text())["decks"]:
        want = deck.get("listSha256")
        if want and hashlib.sha256((manifest_path.parent / deck["file"]).read_bytes()).hexdigest() != want:
            problems.append(f"{deck['file']} no longer matches its listSha256 in the manifest")
    meta = json.loads(meta_path.read_text())
    if meta.get("manifest_id") != manifest_id or meta.get("deck_digest") != deck_digest:
        problems.append(f"decks changed since the report was built "
                        f"(report {meta.get('manifest_id')}, manifest {manifest_id})")
    lines = out.read_text().splitlines()[1:]
    have = {line.split("\t", 1)[0] for line in lines}
    missing = sorted(set(deck_cards(decks)) - have)
    if missing:
        problems.append(f"{len(missing)} cards have no row: " + ", ".join(missing))
    bad = sorted({line.split("\t", 2)[1] for line in lines} - STATUSES)
    if bad:
        problems.append("unknown statuses: " + ", ".join(bad))
    tree = phase_tree()
    if tree and meta.get("phase_tree") and tree != meta["phase_tree"]:
        print(f"note: {out.name} was built from engine/phase tree {meta['phase_tree']}, "
              f"now {tree}; rebuild if the change touches card behavior", file=sys.stderr)
    return problems


def main():
    args = sys.argv[1:]
    fmts = list(FORMATS)
    if "--format" in args:
        i = args.index("--format")
        fmts = [args[i + 1]]
        if fmts[0] not in FORMATS:
            sys.exit(f"unknown format {fmts[0]!r}; known: {', '.join(FORMATS)}")
        del args[i:i + 2]
    if args == ["--check"]:
        failed = False
        for fmt in fmts:
            problems = check(fmt)
            out = report_paths(fmt)[0].name
            if problems:
                failed = True
                print(f"{out} is stale:\n  " + "\n  ".join(problems), file=sys.stderr)
            else:
                print(f"{out} matches {load_manifest(fmt)[0]}")
        if failed:
            print("Rebuild: python3 -I harness/card-trust/build_phase.py PHASE_DIR", file=sys.stderr)
            sys.exit(1)
    elif len(args) == 1 and not args[0].startswith("-"):
        phase = pathlib.Path(args[0])
        data, sim_names = PhaseData(phase), antikythera_names()
        for fmt in fmts:
            build(fmt, phase, data, sim_names)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
