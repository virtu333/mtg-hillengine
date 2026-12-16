#!/usr/bin/env python3
"""Read-only maintenance checks against the live workspace and game servers.

Each command prints one JSON object: {"check", "attention": [...], "info": {...}}.
"attention" lists only what a person should look at; an empty list means stay quiet.
Nothing here writes to production. The only file written is the local state file,
which remembers what earlier runs already reported.

Usage:
  check.py daily  --login FILE [--state DIR]   health, new reports, card data age, reading spend
  check.py meta   --login FILE [--state DIR]   weekly meta share refresh ran and matched
  check.py backup --login FILE [--state DIR]   download a backup, restore it locally, compare counts
  check.py events --login FILE [--state DIR]   enough upcoming big events in the event list

The login file holds "Name: ..." and "Password: ..." lines for an admin profile.
Standard library only, so it runs anywhere Python 3.9+ does.
"""

from __future__ import annotations

import argparse
import datetime as dt
import http.cookiejar
import json
import os
import re
import sqlite3
import sys
import tempfile
import urllib.error
import urllib.request

WORKSPACE = os.environ.get("WORKSPACE_URL", "https://mtg-hillengine-production.up.railway.app")
PHASE_SERVER = os.environ.get("PHASE_SERVER_URL", "https://phase-server-production-5194e40c.up.railway.app")
PHASE_WEB = os.environ.get("PHASE_WEB_URL", "https://phase-web-production.up.railway.app")

# Reports from these profiles are our own test rows, never team feedback.
TEST_PLAYERS = re.compile(r"^claude-test", re.I)
CARD_DATA_MAX_DAYS = 10  # start script refreshes cards older than 7 days, but only on a restart
META_MAX_DAYS = 9  # weekly refresh, checked hourly
READING_WARN_SHARE = 0.8  # of the monthly dollar cap
EVENTS_MIN_AHEAD = 2  # big events in the next 90 days
BIG_EVENT_KINDS = {"national"}  # EventKind in workspace/shared/events.ts: national, local, arena, mtgo


def now() -> dt.datetime:
    return dt.datetime.now(dt.timezone.utc)


def parse_time(s: str) -> dt.datetime:
    return dt.datetime.fromisoformat(s.replace("Z", "+00:00"))


class Client:
    def __init__(self, login_file: str):
        text = open(login_file, encoding="utf-8").read()
        name = re.search(r"^Name:\s*(.+)$", text, re.M)
        pw = re.search(r"^Password:\s*(.+)$", text, re.M)
        if not name or not pw:
            sys.exit("login file needs Name: and Password: lines")
        self.opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
        me = self.post("/api/auth/login", {"name": name.group(1).strip(), "password": pw.group(1).strip()})
        if not me.get("admin"):
            sys.exit("the login profile is not an admin; reports and backups need one")

    def post(self, path: str, body: dict) -> dict:
        req = urllib.request.Request(WORKSPACE + path, data=json.dumps(body).encode(), headers={"content-type": "application/json"})
        with self.opener.open(req, timeout=60) as r:
            return json.load(r)

    def get(self, path: str):
        with self.opener.open(WORKSPACE + path, timeout=60) as r:
            return json.load(r)

    def raw(self, path: str) -> bytes:
        with self.opener.open(WORKSPACE + path, timeout=300) as r:
            return r.read()


class State:
    def __init__(self, directory: str):
        os.makedirs(directory, exist_ok=True)
        self.path = os.path.join(directory, "state.json")
        try:
            self.data = json.load(open(self.path, encoding="utf-8"))
        except (FileNotFoundError, json.JSONDecodeError):
            self.data = {}

    def save(self) -> None:
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.data, f, indent=1, sort_keys=True)
        os.replace(tmp, self.path)


def status_of(url: str) -> int | str:
    try:
        with urllib.request.urlopen(url, timeout=30) as r:
            return r.status
    except urllib.error.HTTPError as e:
        return e.code
    except Exception as e:  # noqa: BLE001 - any network failure means "down" here
        return f"{type(e).__name__}: {e}"


def up(code: int | str) -> bool:
    # phase-web answers 401/302 for its basic-auth gate; that still means it is serving.
    return isinstance(code, int) and (code < 400 or code == 401)


def daily(c: Client, st: State) -> dict:
    attention: list[str] = []
    info: dict = {}

    for label, url in (("workspace", WORKSPACE + "/api/meta"), ("phase-server", PHASE_SERVER + "/health"), ("phase-web", PHASE_WEB + "/")):
        code = status_of(url)
        info[label] = code
        if not up(code):
            attention.append(f"{label} is not answering ({code}).")

    meta = c.get("/api/meta")
    age = (now() - parse_time(meta["cardsUpdatedAt"])).days
    info["card_data_days_old"] = age
    if age > CARD_DATA_MAX_DAYS:
        attention.append(f"Workspace card data is {age} days old; it refreshes only when the service restarts (production change, ask Dave).")

    seen = set(st.data.get("reports_seen", []))
    reports = c.get("/api/table-reports")
    fresh = [r for r in reports if r["id"] not in seen and not TEST_PLAYERS.match(r.get("player") or "")]
    info["reports_total"] = len(reports)
    info["new_reports"] = [
        {k: r.get(k) for k in ("id", "createdAt", "player", "kind", "table", "page", "prompt", "waited", "turn", "step", "note", "log", "mode", "key", "matchId", "recordId")}
        for r in fresh
    ]
    if fresh:
        attention.append(f"{len(fresh)} new report(s) from the team.")
    st.data["reports_seen"] = sorted(seen | {r["id"] for r in reports})

    reading = c.get("/api/events-reading")
    month = reading.get("month") or {}
    cap = (reading.get("settings") or {}).get("monthlyCap") or 0
    spent = month.get("spent") or 0
    info["reading_spent"] = round(spent, 2)
    info["reading_cap"] = cap
    if cap and spent >= cap * READING_WARN_SHARE:
        attention.append(f"Screenshot reading has spent ${spent:.2f} of its ${cap} monthly cap.")

    matches = c.get("/api/matches")
    info["matches_total"] = len(matches)
    st.data["matches_last_seen"] = len(matches)
    return {"check": "daily", "attention": attention, "info": info}


def meta(c: Client, st: State) -> dict:
    attention: list[str] = []
    info: dict = {}
    formats = sorted({d.get("format") or "standard" for d in c.get("/api/decks") if not d.get("archived")})
    last_ids = st.data.setdefault("meta_last", {})
    for fmt in formats:
        r = c.get(f"/api/meta-refresh?format={fmt}")
        if r.get("source") is None:
            continue
        last = r.get("last")
        if not last:
            attention.append(f"{fmt}: meta shares have never been refreshed.")
            continue
        days = (now() - parse_time(last["at"])).days
        info[fmt] = {"at": last["at"], "updated": last.get("updated"), "added": last.get("added"), "dropped": last.get("dropped"), "skipped": last.get("skipped")}
        if days > META_MAX_DAYS:
            attention.append(f"{fmt}: meta shares last refreshed {days} days ago (weekly refresh may be failing).")
        if last_ids.get(fmt) == last["id"]:
            continue  # already reported this run
        last_ids[fmt] = last["id"]
        if last.get("dropped"):
            attention.append(f"{fmt}: decks no longer on the metagame page: {', '.join(last['dropped'])}.")
        if last.get("skipped"):
            attention.append(f"{fmt}: archetypes skipped: {'; '.join(last['skipped'])}.")
        if last.get("added"):
            attention.append(f"{fmt}: new meta decks added: {', '.join(last['added'])}.")
    return {"check": "meta", "attention": attention, "info": info}


def backup(c: Client, st: State) -> dict:
    attention: list[str] = []
    info: dict = {}
    live = {
        "decks": len(c.get("/api/decks")),
        "matches": len(c.get("/api/matches")),
        "tableReports": len(c.get("/api/table-reports")),
        "players": len(c.get("/api/players")),
    }
    blob = c.raw("/api/admin/backup")
    info["bytes"] = len(blob)
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, "restore.sqlite")
        with open(path, "wb") as f:
            f.write(blob)
        db = sqlite3.connect(path)
        try:
            integrity = db.execute("PRAGMA integrity_check").fetchone()[0]
            counts = dict(db.execute("SELECT collection, COUNT(*) FROM docs GROUP BY collection").fetchall())
            bad_json = 0
            for (data,) in db.execute("SELECT data FROM docs"):
                try:
                    json.loads(data)
                except json.JSONDecodeError:
                    bad_json += 1
        finally:
            db.close()
    info["integrity"] = integrity
    info["restored_counts"] = counts
    info["live_counts"] = live
    if integrity != "ok":
        attention.append(f"Restored backup failed the integrity check: {integrity}.")
    if bad_json:
        attention.append(f"{bad_json} rows in the restored backup are not valid JSON.")
    for coll, n in live.items():
        got = counts.get(coll, 0)
        # Rows can arrive between the live read and the backup, so the backup may hold more, never fewer.
        if got < n:
            attention.append(f"Restored backup has {got} {coll}, live has {n}.")
    st.data["backup_last"] = {"at": now().isoformat(), "ok": not attention, "counts": counts}
    return {"check": "backup", "attention": attention, "info": info}


def events(c: Client, st: State) -> dict:
    attention: list[str] = []
    upcoming = c.get("/api/events")
    horizon = (now() + dt.timedelta(days=90)).date().isoformat()
    big = [e for e in upcoming if e["start"] <= horizon and str(e.get("kind", "")).lower() in BIG_EVENT_KINDS]
    info = {
        "upcoming": len(upcoming),
        "big_next_90_days": [f"{e['start']} {e['name']} ({e.get('kind')}, {e.get('format') or '?'})" for e in big],
        "kinds_seen": sorted({str(e.get("kind")) for e in upcoming}),
        "last_listed": max((e["start"] for e in upcoming), default=None),
    }
    if len(big) < EVENTS_MIN_AHEAD:
        attention.append(f"Only {len(big)} big event(s) in the next 90 days in the event list; add the next season's events.")
    return {"check": "events", "attention": attention, "info": info}


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("check", choices=["daily", "meta", "backup", "events"])
    ap.add_argument("--login", required=True, help="file with Name: and Password: lines for an admin profile")
    ap.add_argument("--state", default="/mnt/project-files/maintenance", help="directory for state.json")
    args = ap.parse_args()
    st = State(args.state)
    client = Client(args.login)
    out = {"daily": daily, "meta": meta, "backup": backup, "events": events}[args.check](client, st)
    out["at"] = now().isoformat(timespec="seconds")
    st.save()
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
