# Phase on Railway

Two Railway services run the vendored Phase engine (`engine/phase`) next to the workspace:

| Service | Image | Port | What it is |
|---|---|---|---|
| `phase-server` | `ghcr.io/virtu333/phase-server:latest` | 9374 | Game server (WebSocket at `/ws`). Posts finished matches to the workspace. |
| `phase-web` | `ghcr.io/virtu333/phase-web:latest` | 8080 | Browser client on nginx, behind the workspace sign-in (or the team password, user `team`). |

The images are built by `.github/workflows/phase-images.yml` on every push to `main` that touches `engine/phase/` or this folder, and can be run by hand from the Actions tab. The release WASM build needs more memory than Railway's builders reliably give, so it runs on GitHub and Railway only pulls the images. Card data, the server binaries and the release WASM build as parallel jobs, each with its own layer cache, and a last job puts their results into the images (see the comments in the workflow and `Dockerfile`). A change to the Rust sources takes about 35 minutes; a change that leaves them alone (client, deploy files) reuses all of them and takes about 10. Pull requests build the images without pushing them.

If a build warns that `crates/phase-ast/data/known-tokens.toml` (or `oracle-subtypes.json`) is older than this week's MTGJSON, new token printings or creature types have been published. The images still match each other, because the card data, server and WASM all use the committed files. To pick up the new ones, run `engine/phase/scripts/gen-card-data.sh` (or take the run's `catalog` artifact) and commit the regenerated files.

## One-time setup

1. Run the "Phase images" workflow once (Actions tab, Run workflow), so the images exist.
2. On GitHub, open each package (profile → Packages → `phase-server`, `phase-web`) → Package settings → Change visibility → Public. Railway can pull private images only on its Pro plan.
3. In the Railway project that has the workspace, add `phase-server`: New → Docker Image → `ghcr.io/virtu333/phase-server:latest`.
   - Attach a volume at `/data` (game database).
   - Variables:
     - `PHASE_NO_SANDBOX` = `1`
     - `PHASE_FIXED_STOPS` = `1` (MTGO-style stops)
     - `PHASE_WORKSPACE_URL` = `http://${{workspace.RAILWAY_PRIVATE_DOMAIN}}:8080` (use the workspace service's name in place of `workspace`; the port is the workspace's `PORT`, 8080 on Railway, not the local default 8787). Finished matches and decision logs wait in an outbox on the volume (`/data/decisions/outbox`, or `PHASE_OUTBOX_DIR`) until the workspace takes them, so a workspace redeploy or outage loses nothing. Records the workspace rejects as malformed move to `outbox/refused/`.
     - `PHASE_WORKSPACE_TOKEN` = `${{workspace.TEAM_PASSWORD}}`. With it set, watching a game needs a ticket the workspace signs for a signed-in profile (`/api/auth/spectate-ticket`, with `PHASE_SERVER_TOKEN` or else `TEAM_PASSWORD`, so the two must match), so only the team's profiles can spectate. Better: give the game server its own key. Set the same new random value as `PHASE_WORKSPACE_TOKEN` here and as `PHASE_SERVER_TOKEN` on the workspace, and restart both together. The team password, which every teammate has as the invite code, then no longer files matches or decision logs, signs spectator tickets or reads Review positions. Results the game server could not send while the two differed stay in its outbox and are sent again.
     - `PHASE_ALLOWED_ORIGIN` = `https://${{phase-web.RAILWAY_PUBLIC_DOMAIN}}`
     - `PHASE_DECISIONS_DIR` = `/data/decisions` (records every decision in games between people; see [docs/decision-logs.md](../../docs/decision-logs.md))
   - Networking → Generate Domain, port 9374. Health check path `/health`.
4. Add `phase-web`: New → Docker Image → `ghcr.io/virtu333/phase-web:latest`.
   - Variables:
     - `TEAM_PASSWORD` = `${{workspace.TEAM_PASSWORD}}`
     - `PHASE_MULTIPLAYER_SERVER_URL` = `wss://${{phase-server.RAILWAY_PUBLIC_DOMAIN}}/ws`
     - `PHASE_RECORDING_NOTICE` = `Games here are recorded for team training data.` (one line on the multiplayer lobby; set it whenever `PHASE_DECISIONS_DIR` is on)
     - `PHASE_WORKSPACE_URL` = `http://${{workspace.RAILWAY_PRIVATE_DOMAIN}}:8080` (same as the server's). Lists the workspace's Standard decks in every player's Phase deck list, as "Name (team)" and "Name (gauntlet)", refreshed each time Phase starts.
   - Networking → Generate Domain, port 8080.
5. Sign-in through workspace profiles (replaces the basic-auth prompt). On `phase-web`:
   - `TEAM_SIGN_IN` = `profiles` (uses `PHASE_WORKSPACE_URL` from step 4). Without a usable `PHASE_WORKSPACE_URL`, or with any other `TEAM_SIGN_IN` value, the container stops at start rather than serving the client open.
   - Optional, to put the game socket behind the same sign-in: `PHASE_SERVER_UPSTREAM` = `http://${{phase-server.RAILWAY_PRIVATE_DOMAIN}}:9374`, and change `PHASE_MULTIPLAYER_SERVER_URL` to `wss://${{phase-web.RAILWAY_PUBLIC_DOMAIN}}/ws`.

   On the workspace: `GAME_URL` = `https://${{phase-web.RAILWAY_PUBLIC_DOMAIN}}` and `PUBLIC_URL` = `https://${{RAILWAY_PUBLIC_DOMAIN}}`. With `TEAM_SIGN_IN=profiles`, `TEAM_PASSWORD` on `phase-web` is ignored.
6. Optional, for redeploys right after each build: Railway project → Settings → Tokens → create a project token, and save it on GitHub as the repository secret `RAILWAY_TOKEN`. Without it, redeploy the two services by hand after a build.

## Build locally

```sh
docker build -f deploy/phase/Dockerfile --build-context deploy=deploy/phase --target server -t phase-server engine/phase
docker build -f deploy/phase/Dockerfile --build-context deploy=deploy/phase --target web -t phase-web engine/phase
```

## Bots and goldfishing

Games against the AI run in the browser, not on `phase-server`, so `PHASE_NO_SANDBOX` doesn't apply to them and they are never reported to the workspace. Pick "Goldfish (does nothing)" as the opponent's difficulty to practise a deck alone: it keeps its hand, never plays a card, never attacks or blocks, and the results screen says which of your turns you won on. Undo and Rematch work as in any AI game.

## Known gaps

- Server-hosted drafts are off: the build doesn't produce `draft-pools.json`, so the server logs a warning at start. Constructed play is unaffected.
- The game server has no password of its own. `PHASE_ALLOWED_ORIGIN` keeps other websites' pages from opening game sockets, but a non-browser client that knows the address can still connect. With `PHASE_SERVER_UPSTREAM` the socket is also served behind the sign-in on the web domain; removing the server's public domain then closes the open one.
- The game server takes player names from the client. Behind the sign-in the client always sends the profile's name, but the server does not check it.
