# Clayton's Wizards' Workshop

The team's testing workspace: decks with versions, sideboard guides, mulligan practice and stats, the metagame, matches and matchup numbers, the question backlog, Review of recorded games, and events. It has no rules engine of its own. Games are played on the Phase table (`engine/phase`), and the game server reports finished matches and decision logs to it through one endpoint (see [docs/engine-adapter.md](docs/engine-adapter.md)).

Mockups: https://claude.ai/artifact/ByeziMa3icCsGp23kQJ6kd

## Run it

Requires Node 22.13 or later.

```sh
cd workspace
npm install
npm run cards:sync   # downloads Scryfall's Oracle cards to data/cards.json (about 12 MB)
npm run dev          # API on :8787, app on http://localhost:5173
```

For the team, build once and run one process:

```sh
npm run build
TEAM_PASSWORD=... npm start   # serves the app and API on :8787
```

| Variable | Default | Meaning |
|---|---|---|
| `TEAM_PASSWORD` | unset | Old shared password. Works as an invite code, and as an API token (`Authorization: Bearer`, or Basic from the game site) that can only read and send results (`POST /api/ingest/match`, `/decisions`, `/sim`, `/outside`): the game server and the sim scripts use it. It can't edit, and admin routes refuse it. Without it and before the first profile exists, the app is open; only do that on a private machine. |
| `ADMIN_TOKEN` | unset | A bearer token with admin rights, for scripts that need them (decision-log export, `GET /api/admin/backup`). Off when unset; signed-in admins can do the same in the browser. |
| `PHASE_SERVER_TOKEN` | unset | The game server's own key: the same value as its `PHASE_WORKSPACE_TOKEN`. Set to something other than `TEAM_PASSWORD`, it is the only bearer that files Phase matches and decision logs (the team password, which every teammate has as the invite code, is then refused for those), and it signs spectator tickets and the Review requests to the game server. Unset, the team password stands in for it. |
| `TEAM_TIME_ZONE` | `America/Los_Angeles` | The day every server-picked date uses: day sessions, which events are past, daily limits, the Review queue. |
| `BACKUP_HOURS`, `BACKUP_KEEP`, `BACKUP_DIR` | 24, 14, `$DATA_DIR/backups` | Copies of the database every `BACKUP_HOURS`, keeping the newest `BACKUP_KEEP`. A start makes a copy only when the newest is older than `BACKUP_HOURS`, so a day of restarts does not push the older copies out. `BACKUP_HOURS=0` turns them off. They live on the same volume, so download one now and then: `GET /api/admin/backup` (admins) returns a fresh copy. Decision logs and voice notes are files next to the database and are not in it. |
| `ANTHROPIC_API_KEY` | unset | Turns on reading a pasted event link or screenshot into the Add event form. Billed per read to the key's account; admins set a monthly dollar limit and reads per person per day under Events, Reading limits (defaults $5 and 10). |
| `EVENT_READER_MODEL` | `claude-sonnet-5-5` | Model used to read events. |
| `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET` | unset | Turns on "Sign in with Discord". Redirect URL: `<PUBLIC_URL>/api/auth/discord/callback`. |
| `DISCORD_GUILD_ID` | unset | Members of this Discord server can make a profile without an invite code. |
| `PUBLIC_URL` | from the request | This site's https origin. Needed for the game sign-in; also keeps the Discord redirect URL off proxy headers. Cookies are marked Secure when a request came over https (by the proxy's `X-Forwarded-Proto`), so `npm start` on plain http on your own machine still signs in. |
| `GAME_URL` | unset | The game client's https origin. Turns on the Play link and the sign-in hand-off to the game. |
| `PORT` | 8787 | |
| `DATA_DIR` | `./data` | Where `workspace.sqlite` and `cards.json` live. Back this folder up. |
| `SEED_DECKS` | on | `0` skips the starting decks. |

Re-run `npm run cards:sync` after a set release or a ban announcement.

### Starting decks

On start the server adds the decks in `seed/standard-meta.json`: MTGGoldfish's featured list for each top Standard archetype (fetched 2026-12-14), with its metagame share as the field share. The St. Louis candidates are "Ours", the rest "Gauntlet". Names follow the team (Goldfish's Selesnya Aggro is Selesnya Michelangelo, Boros Momo is Boros Pixie).

Each name is added once. A seeded deck that is later edited, renamed, archived or deleted is never touched or brought back. A deck with the same name that already has a list is left alone; one without a list (registered by match logging) gets the seed list as v1 and keeps its type. Seeding waits for a start that has card data. To add archetypes from a later snapshot, update the manifest and give it a new `id`; existing decks keep their lists.

## Profiles and sign-in

Everyone signs in with their own profile: a name and password, Discord, or both. A profile is the player of that name, so matches already logged under that name stay theirs. Making a profile needs an invite code (anyone signed in can make one on their profile page; anyone can join with a code until it expires or is revoked. Admins' codes last a week by default and admins can pick 1 day to 30 days; everyone else's last 3 days), the old team password, or membership of the team's Discord server when `DISCORD_GUILD_ID` is set. The first profile is an admin. Admins can make other admins and turn profiles off.

The profile page shows the player's record. The game client takes its player name and stops from the profile and saves stop changes back to it, so they follow the player between devices.

The game client lives on its own domain, so it can't read this site's cookie. Its nginx asks `/api/auth/check` (through `/api/auth/` on its own domain, proxied here) and sends signed-out visitors through `/api/auth/sso/start` to `/api/auth/sso` here, which passes back a one-time ticket that only works in the same browser. Setup is in `deploy/phase/README.md`.

## Host it on Railway

`Dockerfile` and `railway.json` in this folder are the deploy config. In the Railway service:

- Settings → Source: this repo, branch `main`, Root Directory `/workspace`.
- Add a volume mounted at `/data`. The database and card file live there; without it every deploy starts empty.
- Variables: `TEAM_PASSWORD`, and for profiles `PUBLIC_URL`, `GAME_URL`, `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `DISCORD_GUILD_ID` (see above). Railway sets `PORT`.
- Settings → Networking: Generate Domain.

On start the container downloads Scryfall's cards into `/data/cards.json` if the file is missing or more than 7 days old, so a redeploy refreshes cards after a set release. A failed download keeps the old file. The health check is `/api/meta`.

To run the same image elsewhere: `docker build -t workspace . && docker run -p 8787:8787 -v workspace-data:/data -e TEAM_PASSWORD=... workspace`.

## What's here

| Screen | What it does |
|---|---|
| Play | The button at the top of the nav. Pick a deck (with its colors, last played first), a build if the deck has variants, and what the match counts toward: **Not counted** (kept), **Counted** (team games, count toward win rates) or one open question. Against a teammate, the sheet first lists the games waiting for an opponent (the lobby): **Join** asks only for your deck, and the host's best-of, table help, lists and counts-toward hold for the match. **Host** lists your game until someone joins; one open game per player, and hosting again closes the last one. When a teammate is waiting, the nav shows the count and every page shows a line with Join. Invite links (`#/join/<id>`, Copy link on your game) open the sheet on that game, after sign-in if needed. When the match comes back, it is filed by the host's pick: that day's "Team games" session, the question's session, or practice, but only if each player played exactly the list they picked (matched by hash). Matches started outside the lobby fall back to the newest pick by either player in the last 12 hours. |
| Decks | Paste an Arena or MTGO list. The list has two groups: **Focus**, the decks the team is working on now (a Pin toggle on each deck; every change is kept in a pin history, `GET /api/pins`), and **Meta**, every other deck by meta share. Every deck has the same features. Each deck shows its colors (from nonland cards; a splash of 4 or fewer cards is smaller) and its meta share. Meta shares come from MTGGoldfish's metagame page for the format, or from MTGO results (the Videre Project's API) when that page can't be read: a weekly run on its own (set `META_REFRESH=0` to turn it off), and an admin-only **Update shares** button, at most once a day. A refresh matches each deck to an archetype (by the link its starting list came from, then by name), clears the share of a matched deck whose archetype left the page (the deck stays), and adds archetypes with at least 1% of the meta as new unpinned decks with their featured list. A refresh from MTGO clears no shares and skips an archetype whose list we already have under another name. A Meta deck whose list is over a week old offers a **newer list** from recent MTGO results: it becomes the next main version, or a variant when someone here has changed the deck or it is a Focus deck. Each edit makes a new immutable version with a diff and a note. **New variant** branches a named line off any version (for example "Duress main"); version numbers stay unique per deck, so v6 is one list everywhere. The builds graph shows main and each variant, with each version's counted record. **Make main** adopts a variant's list as the next main version. A new version or variant starts with a copy of its parent's sideboard guide, checked against its own 75. Legality check for Standard (60 minimum, 15 sideboard, copy limits including "any number" cards, banned and not-legal cards). Export back to Arena or MTGO text. Under the list, **In match notes** shows what the team wrote about each card. |
| Sideboard guide | A tab on every deck, for the selected build. Per-matchup ins and outs checked against that build's 75: counts, cards not in the list, main deck minimum and sideboard limit, overlapping matchups, a required unknown-opponent plan. Shows the swap from one post-board configuration to another. A guide can be frozen. (`#/sideboarding` still opens the old page.) |
| Matches | Sessions of matches. A session has a mode: counted, controlled test, leagues and ladder, rehearsal, or practice. Practice never counts. Matches are entered by hand (MTGO, Arena, paper) or arrive from the engine. A single match can be marked "don't count". **Log match** records a league or ladder match without setting up a session: it goes to that day's ladder session. Each game has a note, the match has takeaways and loss reasons, and each game or the whole match can have voice recordings. **Export** downloads the log as CSV in the sheet's columns. |
| Matchups | Match win rate per pairing with a 95% Wilson interval, game 1 vs post-board, play vs draw, and tagged loss reasons. "Current" means the newest main-line version; variants show with all versions. The field column weights by each gauntlet deck's field share. |
| Questions | The test backlog, ordered by chance the answer changes the decision × cost of being wrong ÷ hours. Each row shows the decision it feeds, how many counted matches it has, and a Play button. The captain can move one to the top with a reason. |
| Events | One list of upcoming tournaments, by month, with filters for national, local, Arena and MTGO events and for format. The big North American events are seeded; anyone adds others by hand or by pasting a link or screenshot, which Claude reads into a form to check (with spend limits). Each person marks Going or Maybe, and a Qualified panel shows who holds which invite. An event's page has **Plan** (the testing window, which decks were focus decks on each day from the pin history, and their games and win rates in that window), **Lists** (each pilot's packet for that event) and **Results** (record, finish, deck, what we learned, the field). Packets: a frozen release for one pilot and event: list with checksum, frozen sideboard guide, keeps, risks, minority view. Changes make a new release. A released guide is rechecked when opened and any errors are listed. Prints cleanly. |

Voice recordings are stored in `DATA_DIR/voice` (the Railway volume). They are not transcribed yet; see [docs/roadmap.md](docs/roadmap.md).

Legality uses Scryfall's current status, so a list is checked as of the last card sync, not a future event date.

Each match carries one format, and both its decks belong to it. The same list or deck name can be registered in two formats and stays two decks. Decks, Matches and Matchups show one format at a time: the format switch in the nav, shown once an admin turns on a second format (Profile, Formats). Turning Modern or Pioneer on lists its decks in Play and adds its starting decks once (`seed/<format>-meta.json`); Events cover every format. Each deck says which of its cards may not work right in games, from `seed/card-gaps.json` (rebuild with `python3 -I harness/card-trust/build_gaps.py PHASE_DIR` after card data changes). Older matches get their format from their decks; `npm run formats` checks this and writes it down (dry run first). See [docs/format-identity.md](../docs/format-identity.md), which also covers Standard rotation.

## Layout

```
shared/   pure TypeScript used by both sides: decklist parsing, legality, guide compiler, stats, analytics, engine record types
server/   Hono API on node:sqlite (one JSON document table)
web/      React app
scripts/  card sync
test/     vitest: parsing, legality, guides, stats, and the API end to end
```

`npm test` runs the tests. `npm run typecheck` checks types.
