#!/usr/bin/env python3
"""Refresh the Modern gauntlet from MTGGoldfish (workspace/seed/modern-meta.json).

Usage (from the repo root):  python3 -I harness/gauntlet/fetch_modern.py [--date YYYY-MM-DD]

For each archetype in ARCHETYPES it reads the 30-day metagame share from the
Modern metagame page and the archetype page's featured list (a real finish:
event, placement, date and source are recorded in the deck file header and the
manifest), then writes workspace/seed/modern/<file>.txt and the manifest.

Nothing in the workspace reads this manifest yet: the workspace seeds Standard
only (workspace/server/index.ts). The card reports read it
(harness/card-trust/build_phase.py --format modern).

Existing deck files are overwritten, so review `git diff workspace/seed/modern`
before committing a refresh. Pilot edits belong in the workspace, not here.
"""
import argparse, datetime, hashlib, html, json, pathlib, re, sys, time, urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]
SEED = ROOT / "workspace" / "seed"
SITE = "https://www.mtggoldfish.com"

# name, archetype slug, wave. Waves follow the Modern spec (section 5):
# 1 = the first two pilot lists, 2 = Prowess and Rakdos, 3 = the next
# event-relevant lists, 4 = the rest of the top of the field.
ARCHETYPES = [
    ("Boros Energy", "modern-boros-energy", 1),
    ("Affinity", "modern-affinity", 1),
    ("Izzet Prowess", "modern-izzet-prowess", 2),
    ("Rakdos Midrange", "modern-rakdos-midrange", 2),
    ("Dimir Frog", "modern-dimir-midrange", 3),
    ("Amulet Titan", "amulet-titan", 3),
    ("Eldrazi Tron", "eldrazi-tron", 3),
    ("Ruby Storm", "modern-ruby-storm", 3),
    ("Esper Blink", "modern-esper-blink", 4),
    ("Goryo's Vengeance", "modern-goryo-s-vengeance", 4),
    ("Grixis Reanimator", "modern-grixis-reanimator", 4),
    ("Living End", "modern-living-end", 4),
    ("Jeskai Energy", "modern-jeskai-energy", 4),
    ("Neobrand", "neobrand", 4),
]


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (hill gauntlet refresh)"})
    for attempt in range(4):
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                return r.read().decode("utf-8")
        except Exception:
            if attempt == 3:
                raise
            time.sleep(2 ** attempt)


def shares():
    """slug -> (share, deck count) from the 30-day metagame page."""
    page = get(f"{SITE}/metagame/modern/full")
    out = {}
    for tile in page.split("<div class='archetype-tile' id=")[1:]:
        slug = re.search(r'href="/archetype/([^"#]+)#paper"', tile)
        stat = re.search(r"archetype-tile-statistic-value'>\s*([\d.]+)%\s*"
                         r"<span class='archetype-tile-statistic-value-extra-data'>\s*\((\d+)\)", tile)
        if slug and stat:
            out[slug.group(1)] = (round(float(stat.group(1)) / 100, 4), int(stat.group(2)))
    total = sum(n for _, n in out.values())
    return out, total


def featured(slug):
    page = get(f"{SITE}/archetype/{slug}")
    info = re.search(r"<p class='deck-container-information'>(.*?)</p>", page, re.S).group(1)
    event = re.search(r'Event: <a href="(/tournament/\d+)">([^<]+)</a>,?\s*([^<]*)', info)
    date = re.search(r"Deck Date: ([A-Za-z]+ \d+, \d{4})", info)
    source = re.search(r'Deck Source:\s*<a href="([^"]+)"', info)
    deck_id = re.search(r'href="/deck/download/(\d+)"', page).group(1)
    text = get(f"{SITE}/deck/download/{deck_id}")
    return {
        "deck_url": f"{SITE}/deck/{deck_id}",
        "event": html.unescape(event.group(2)).strip() if event else None,
        "event_url": SITE + event.group(1) if event else None,
        "finish": (" ".join(html.unescape(event.group(3)).split()).strip(" ,") or None) if event else None,
        "deck_date": datetime.datetime.strptime(date.group(1), "%b %d, %Y").date().isoformat() if date else None,
        "source": html.unescape(source.group(1)) if source else None,
    }, text


def normalize(text):
    """Goldfish text export -> our deck file body (main, blank, sideboard)."""
    main, side, cur = [], [], None
    cur = main
    for line in text.replace("\r", "").split("\n"):
        line = line.strip()
        if not line:
            if main:
                cur = side
            continue
        n, name = line.split(" ", 1)
        # split cards come as "Wear/Tear"; Phase and the workspace use "Wear // Tear"
        name = re.sub(r"\s*/\s*", " // ", name) if "/" in name and "//" not in name else name
        cur.append(f"{int(n)} {name}")
    return main, side


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--date", default=datetime.date.today().isoformat())
    args = ap.parse_args()
    share, total = shares()
    decks = []
    outdir = SEED / "modern"
    outdir.mkdir(exist_ok=True)
    for name, slug, wave in ARCHETYPES:
        meta, text = featured(slug)
        main_, side = normalize(text)
        if sum(int(l.split()[0]) for l in main_) < 60 or sum(int(l.split()[0]) for l in side) > 15:
            sys.exit(f"{name}: odd list size, check {meta['deck_url']}")
        fname = slug.removeprefix("modern-") + ".txt"
        s, count = share.get(slug, (None, None))
        header = [
            f"# {fname[:-4]}: MTGGoldfish Modern archetype page, featured list, fetched {args.date}",
            f"# ({SITE}/archetype/{slug}). Metagame share {s * 100:.1f}% of {total} decks, 30 days."
            if s is not None else f"# ({SITE}/archetype/{slug}). Metagame share not listed.",
            f"# {meta['event']}, {meta['finish']}, {meta['deck_date']}. {meta['deck_url']}",
        ]
        body = "\n".join(header + main_ + ["", "sideboard"] + side) + "\n"
        (outdir / fname).write_text(body)
        decks.append({
            "name": name,
            "kind": "gauntlet",
            "wave": wave,
            "fieldShare": s,
            "fieldDecks": count,
            "file": f"modern/{fname}",
            "url": f"{SITE}/archetype/{slug}",
            **{k: v for k, v in meta.items()},
            "listSha256": hashlib.sha256(body.encode()).hexdigest(),
        })
        print(f"{name:20s} wave {wave}  {s}  {meta['event']} {meta['finish']}")
        time.sleep(1)
    manifest = {
        "id": f"modern-meta-{args.date}",
        "format": "modern",
        "source": f"MTGGoldfish Modern metagame, 30-day shares over {total} decks, "
                  f"featured list per archetype, fetched {args.date}",
        "shareMethod": "MTGGoldfish 30-day metagame percentage (published MTGO and paper finishes; "
                       "a sample of successful lists, not an expected field)",
        "decks": decks,
    }
    (SEED / "modern-meta.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {len(decks)} decks; manifest {manifest['id']}")


if __name__ == "__main__":
    main()
