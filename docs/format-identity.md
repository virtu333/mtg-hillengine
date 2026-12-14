# Format identity

Every match carries the format it was played in. Both decks belong to that format, and every grid, export and record reads the format from the match. The same 75, or the same deck name, can be registered in two formats and stays two separate decks with separate results. This is M1 of the Modern proposal (Hill-Modern-Spec, December 2026). Modern play itself is not enabled.

## Where the format comes from

| Step | Rule |
|---|---|
| Deck | `Deck.format` is set when the deck is created and never changes. Versions and variants inherit it. |
| Play link | `POST /api/play` refuses decks the game client can't play (Standard only for now). The link carries `format` (Phase's own name, e.g. `Standard`) and `version` as well as the deck name, so two same-name decks never share a link. |
| Feed | One feed per format. Standard keeps the id `team-decks`. Other formats use `team-decks-<format>`. Each entry also lists `format`, `deckId`, `versionId` and `hash`, which the client ignores. |
| Engine record | Phase's game-over record sends `format` from the game's own format config (`workspace_ingest.rs`). Both seats are looked up among decks of that format only, by `deckVersionId` or list hash. A seat bound to a version from another format is refused. An unknown list becomes a gauntlet deck of that format. A retried record that names a different format is refused. A record without `format` comes from an older Phase build, which only played Standard: it's filed as Standard and tagged `format-not-reported`. |
| Play pick | A pick files a match only if the seat played the picked list and the picked version is in the match's format. |
| Hand-logged match | The match takes our deck's format. The opponent's name is looked up in that format, and a new name becomes a gauntlet deck of that format. A Standard deck against a Modern deck is refused, on create and on edit. A hand-logged match can move to another format only if its opponent moves too. An engine match stays in the format it was played in. |
| Day sessions | The sessions the workspace files games into (Team games, Engine games, Leagues and ladder, question days) are per format. A match can't be moved or reported into a day session of another format. Older Team games, Engine games and ladder sessions count as Standard. Sessions made by hand, and older question days, can hold both formats. |
| Grids | `GET /api/analytics/matrix?format=` and `/api/analytics/sim-matrix?format=` show one format. Leaving out `format` shows Standard, which is what callers from before formats expect. Rows, columns, matches and field weights are all limited to that format. |

## Older records

Matches stored before matches carried a format have none. Readers take the one format their decks share (`resolveFormats` in `workspace/shared/analytics.ts`). A match whose decks disagree, or whose deck version is missing, has no format and counts in no grid until someone settles it. Its notes, results and exclusion can still be edited. Changing one of its decks or its session settles it in our deck's format.

The backfill writes those inferred formats down, so the numbers don't change when it runs:

- `npm run formats` is a dry run. It lists what would be written (match and study formats, and Standard on older day sessions), what needs review, and sessions that hold two formats. Then it compares every Matchups grid (each source, current and all versions) and every simulated grid as computed before formats (everything pooled) with the Standard grid now. Today all data is Standard, so they must be identical. Decks of another format with no results are ignored; a study or match that would leave the Standard grid is reported.
- `npm run formats -- --apply` snapshots the database next to itself (`workspace.sqlite.before-formats-<time>`), writes, then runs the checks again. A second run writes nothing.
- Admins can do the same from their profile page: a "Match formats" card shows the dry run and a Write formats button, which snapshots the database first. It shows only while something is left to write or review. The API is `GET /api/admin/formats` (dry run) and `POST /api/admin/formats/backfill`.

The script exits 1 if anything needs review or the reconciliation finds a difference.

## Rotation

Standard is expected to rotate on January 29, 2027, with the next set's prerelease (not yet confirmed by Wizards). Pre-rotation and post-rotation Standard shouldn't be pooled, but they're still the same format: the same decks, guides and history stay readable. For now the grid takes `from` and `to` (YYYY-MM-DD, by session date), so "Standard since rotation" is `format=standard&from=2027-01-29`. Ban announcements work the same way.

What's left for later builds on that:

- A table of named periods per format (start date, card pool or ban list snapshot), so the grid can offer "Standard, before rotation" and "Standard, after rotation" instead of raw dates.
- Legality checked against the period a deck is registered for, with rotating cards flagged before the date. Today legality uses the card database's current status.
- Readiness and coverage tied to a period's card pool.

None of this needs a new field on matches: the match's format plus its session date place it in a period.
