# Maintenance checks

Read-only checks that scheduled Claude runs use to watch production. They report
back only when something needs a person; a quiet run posts nothing.

`check.py` covers what can be read from the live services:

| Command  | What it looks at | Flags |
|----------|------------------|-------|
| `daily`  | workspace, phase-server and phase-web answer; new table/workspace reports; card data age; screenshot-reading spend | any service down, any new report not from a test profile, card data over 10 days old, reading spend at 80% of the monthly cap |
| `meta`   | the weekly MTGGoldfish meta share refresh for each format with decks | refresh older than 9 days; decks dropped, archetypes skipped or added since the last run |
| `backup` | downloads `/api/admin/backup`, restores it into a temporary SQLite file, runs `integrity_check`, compares row counts with the live API | failed integrity, unreadable rows, fewer rows than live |
| `events` | upcoming events in the event list | fewer than 2 national events in the next 90 days |

```
python3 -I deploy/maintenance/check.py daily --login /mnt/project-files/testing-login.txt
```

The login file needs `Name:` and `Password:` lines for an admin profile. Keep it out of
the repository. Remembered state (reports already seen, last meta run reported) lives in
`--state` (default `/mnt/project-files/maintenance/state.json`).

Nothing here changes production. Restarting a service, changing a variable or restoring a
backup over live data is a production change and goes to Dave first.

The scheduled runs also do these by hand, without this script:

- **Dependencies (monthly):** `npm audit --omit=dev` in `workspace/`, `pnpm audit --prod` in
  `engine/phase/client/`, `cargo audit` in `sim/` and `engine/phase/`. Flag high or critical
  advisories that reach shipped code.
- **Costs (monthly):** the Railway bill for project divine-essence (read-only connector), and
  screenshot-reading spend from the `daily` check.
- **New set and rotation:** before a Standard set release, regenerate card data, rerun the
  card report for every seeded deck, mark rotated decks.
- **Upstream Phase sync (after St. Louis, then every 3 to 4 weeks):** count upstream commits
  since our last sync and note fixes we need; the sync itself is its own thread and PR.
