import { gunzipSync } from "node:zlib";

import type { Browser, BrowserContext, Page } from "@playwright/test";

import type { DeckList, Format } from "./seat";
import type { FakeWorkspace } from "./workspace";

/**
 * A seat played in the real built client (team mode, new table), in its own
 * browser context, against the test's phase-server.
 */

function grouped(names: string[]): Array<{ count: number; name: string }> {
  const counts = new Map<string, number>();
  for (const n of names) counts.set(n, (counts.get(n) ?? 0) + 1);
  return [...counts].map(([name, count]) => ({ count, name }));
}

export interface BrowserSeat {
  context: BrowserContext;
  page: Page;
  name: string;
  deckName: string;
  /** The `type` of every frame the page sent on a WebSocket, in order. */
  sent: string[];
  /** The action `type` of every Action frame the page sent, in order. */
  actions: string[];
}

export async function openBrowserSeat(
  browser: Browser,
  opts: { name: string; serverUrl: string; deck: DeckList; deckName?: string; workspace?: FakeWorkspace; format?: Format },
): Promise<BrowserSeat> {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, serviceWorkers: "block", reducedMotion: "reduce" });
  const deckName = opts.deckName ?? `${opts.name} deck`;
  const saved = JSON.stringify({ main: grouped(opts.deck.main), sideboard: grouped(opts.deck.sideboard ?? []), format: opts.format ?? "Standard" });
  await context.route("**/config.js", (route) => route.fulfill({
    contentType: "application/javascript",
    body: `window.__PHASE_CONFIG__ = ${JSON.stringify({ teamMode: "1", multiplayerServerUrl: opts.serverUrl })};`,
  }));
  // Without a workspace double, the workspace's endpoints answer "signed out".
  // Routes added later win, so the double's routes override this one.
  await context.route("**/api/**", (route) => route.fulfill({ status: 401, json: { error: "signed out" } }));
  if (opts.workspace) await opts.workspace.attach(context, opts.name);
  await context.route("**/feeds/**", (route) => route.fulfill({ status: 404, body: "" }));
  // Card images are not part of what is tested.
  await context.route(/scryfall\.(io|com)/, (route) => route.abort());
  await context.addInitScript(({ deckName, saved, name }) => {
    if (sessionStorage.getItem("e2e-seeded")) return;
    sessionStorage.setItem("e2e-seeded", "1");
    localStorage.setItem(`phase-deck:${deckName}`, saved);
    localStorage.setItem("phase-active-deck", deckName);
    localStorage.setItem("phase-team-table", "new");
    localStorage.setItem("phase-multiplayer", JSON.stringify({ state: { displayName: name }, version: 7 }));
    localStorage.setItem("phase-preferences", JSON.stringify({
      version: 41,
      state: { language: "en", animationSpeedMultiplier: 0, masterVolume: 0, sfxVolume: 0, musicVolume: 0 },
    }));
  }, { deckName, saved, name: opts.name });
  const page = await context.newPage();
  page.setDefaultTimeout(15_000);
  const sent: string[] = [];
  const actions: string[] = [];
  page.on("websocket", (ws) => ws.on("framesent", ({ payload }) => {
    try {
      // Text frames are JSON; binary ones are the wire envelope: a format
      // byte (0 raw, else gzip) and the JSON.
      const json = typeof payload === "string"
        ? payload
        : (payload[0] === 0 ? payload.subarray(1) : gunzipSync(payload.subarray(1))).toString("utf8");
      const frame = JSON.parse(json) as { type?: unknown; data?: { action?: { type?: unknown } } };
      if (typeof frame.type === "string") sent.push(frame.type);
      const action = frame.type === "Action" ? frame.data?.action?.type : undefined;
      if (typeof action === "string") actions.push(action);
    } catch {
      // Not a frame of the game protocol.
    }
  }));
  return { context, page, name: opts.name, deckName, sent, actions };
}

/** Join a game by its code from the team start page, as a workspace invite link does. */
export async function joinFromStart(seat: BrowserSeat, code: string, match: "bo1" | "bo3" = "bo1", format: Format = "Standard"): Promise<void> {
  // The workspace's links leave the format out for Standard.
  const named = format === "Standard" ? "" : `&format=${format.toLowerCase()}`;
  await seat.page.goto(`/start?vs=teammate&match=${match}&join=${code}${named}&deck=${encodeURIComponent(seat.deckName)}`);
  await seat.page.waitForURL(/\/game\//);
}

/** Host a game under `code` from the team start page, as the workspace lobby does. */
export async function hostFromStart(seat: BrowserSeat, code: string, match: "bo1" | "bo3" = "bo3"): Promise<void> {
  await seat.page.goto(`/start?vs=teammate&match=${match}&lobby=e2e-${code}&code=${code}&deck=${encodeURIComponent(seat.deckName)}`);
}
