import { expect, test, type Locator, type Page } from "@playwright/test";

import { openBrowserSeat, joinFromStart, type BrowserSeat } from "./browser";
import { ProtocolSeat, type Assist, type DeckList, type Format } from "./seat";
import type { RunningServer } from "./server";
import type { FakeWorkspace } from "./workspace";
import type { Browser } from "@playwright/test";

let codes = 0;
/** A fresh six-character game code per game in this worker. */
export function nextCode(): string {
  codes += 1;
  // E + two base-36 digits of the pid + three of the count: 46,656 games per worker.
  return `E${(process.pid % 1296).toString(36).padStart(2, "0")}${codes.toString(36).padStart(3, "0")}`.toUpperCase();
}

/** The table drops a click this soon after a new prompt shows (client PROMPT_SETTLE_MS). */
const PROMPT_SETTLE_MS = 400;

/**
 * A second click that races the server: click, wait until `answered` says the
 * first click took effect (the server answered and the prompt is back), then
 * press again at once, as the second half of a double-click or as a quick
 * separate click. A person's double-click is about 400 ms end to end; when
 * this machine's round trip is slower than that, the race can't be staged and
 * the test is skipped rather than passing or failing for the wrong reason.
 *
 * With `shown` (a CSS selector for what the new prompt puts on screen), the
 * page itself times the gap between that appearing and the second click. A
 * quick click that comes PROMPT_SETTLE_MS or more after the new prompt is a
 * real second answer, not a carried-over click; on a slow runner the test
 * would otherwise fail for the wrong reason, so it is skipped instead.
 */
export async function raceSecondClick(
  page: Page,
  target: Locator,
  answered: () => boolean | Promise<boolean>,
  second: "double-click" | "quick click" = "double-click",
  shown?: string,
  windowMs = 400,
): Promise<void> {
  const box = await target.boundingBox();
  if (!box) throw new Error("target is not on screen");
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  if (shown) {
    await page.evaluate((selector) => {
      const race = { shownAt: null as number | null, presses: [] as number[] };
      (window as unknown as { __race: typeof race }).__race = race;
      if (document.querySelector(selector)) throw new Error(`${selector} is on screen before the first click`);
      const observer = new MutationObserver(() => {
        if (race.shownAt === null && document.querySelector(selector)) {
          race.shownAt = performance.now();
          observer.disconnect();
        }
      });
      observer.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
      // Pointer events still fire when the button is disabled (sent); click would not.
      window.addEventListener("pointerup", () => race.presses.push(performance.now()), true);
    }, shown);
  }
  // The first click is a real answer, not one carried over from the prompt before: the table drops
  // any click this soon after a prompt shows, and the caller may have seen this one just now.
  await page.waitForTimeout(PROMPT_SETTLE_MS + 50);
  const start = Date.now();
  await page.mouse.move(x, y);
  await page.mouse.down({ clickCount: 1 });
  await page.mouse.up({ clickCount: 1 });
  while (!(await answered())) {
    if (Date.now() - start > 5_000) throw new Error("the first click had no effect");
    await new Promise((r) => setTimeout(r, 5));
  }
  const elapsed = Date.now() - start;
  if (process.env.E2E_DEBUG) console.log(`second click after ${elapsed} ms`);
  test.skip(elapsed > windowMs, `the server took ${elapsed} ms to answer, longer than a double-click`);
  // A double-click's second press reports detail 2. A quick second click (the
  // pointer moved a little, or a slow double-click) reports detail 1.
  const clickCount = second === "double-click" ? 2 : 1;
  if (second === "quick click") await page.mouse.move(x + 3, y + 2);
  await page.mouse.down({ clickCount });
  await page.mouse.up({ clickCount });
  if (shown) {
    const race = await page.evaluate(() => (window as unknown as { __race: { shownAt: number | null; presses: number[] } }).__race);
    if (race.shownAt === null) throw new Error(`${shown} never showed`);
    if (race.presses.length < 2) throw new Error("the second press was not seen by the page");
    const gap = Math.round(race.presses[1] - race.shownAt);
    console.log(`${test.info().title}: second click ${gap} ms after the new prompt showed`);
    // A few ms of slack: the table stamps the prompt's arrival in the same commit the observer sees.
    // A double-click's second press is dropped however late it comes, so only a quick click can be too late.
    test.skip(second === "quick click" && gap >= PROMPT_SETTLE_MS - 10, `the second click came ${gap} ms after the new prompt, too late to be carried over`);
  }
}

export interface Table {
  host: ProtocolSeat;
  guest: BrowserSeat;
  /** The browser seat's player id. */
  me: number;
}

/**
 * A two-player game: `hostDeck` on a protocol seat that hosts (a sandbox game
 * when `sandbox`, so it can set the board up), `guestDeck` in the browser,
 * joined from the team start page as an invite link does.
 */
export async function openTable(
  browser: Browser,
  server: RunningServer,
  opts: { hostDeck: DeckList; guestDeck: DeckList; sandbox?: boolean; match?: "Bo1" | "Bo3"; decklists?: "Open" | "Closed"; assist?: Assist; workspace?: FakeWorkspace; format?: Format },
): Promise<Table> {
  const code = nextCode();
  const host = await ProtocolSeat.connect(server.url, "Ana");
  let guest: BrowserSeat | undefined;
  try {
    await host.host(opts.hostDeck, { code, sandbox: opts.sandbox, match: opts.match, decklists: opts.decklists, assist: opts.assist, format: opts.format });
    guest = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck: opts.guestDeck, workspace: opts.workspace, format: opts.format });
    await joinFromStart(guest, code, (opts.match ?? "Bo1").toLowerCase() as "bo1" | "bo3", opts.format);
    await host.until("the game to start", () => host.state !== null);
    return { host, guest, me: 1 - host.player };
  } catch (error) {
    host.close();
    await guest?.context.close();
    throw error;
  }
}

/** Settle who plays first: the protocol seat takes the play when it chooses, the browser seat clicks "Play first". */
export async function choosePlayFirst(t: Table, browserPlays = true): Promise<void> {
  const { host, guest } = t;
  await host.until("the play/draw choice", () => host.state?.waiting_for.type !== "ChooseStartingPlayer" || host.waitingSeat() !== null);
  const wf = host.state!.waiting_for;
  if (wf.type !== "ChooseStartingPlayer") return;
  const starter = browserPlays ? t.me : host.player;
  if (host.mine()) {
    await host.play({ type: "ChooseStartingPlayer", data: { player: starter } });
  } else {
    const dialog = guest.page.getByRole("dialog", { name: "Who plays first" });
    await dialog.getByRole("button", { name: browserPlays ? "Play first" : "Draw first" }).click();
  }
  await host.until("the mulligan step", () => host.state?.waiting_for.type === "MulliganDecision");
}

/** The browser seat's entry in the pending mulligan decisions, as the opponent's server view has it. */
/**
 * The browser seat's mulligan entry as the host sees it. While the host is
 * still deciding its own opening, the server shows it every other seat as
 * undecided (count 0), so this reads the truth only once the host has kept.
 */
export function mulliganEntry(t: Table): { mulligan_count: number } | undefined {
  const wf = t.host.state?.waiting_for;
  if (wf?.type !== "MulliganDecision") return undefined;
  const pending = (wf.data as { pending: Array<{ player: number; mulligan_count: number }> }).pending;
  return pending.find((e) => e.player === t.me);
}

/**
 * Answers the takeback request on this page as someone who has read it. The
 * dialog drops a click in its first PROMPT_SETTLE_MS, so a click sent the moment
 * the button shows is sometimes lost.
 */
export async function answerTakeback(page: Page, answer: "Approve" | "Decline"): Promise<void> {
  const button = page.getByRole("button", { name: answer, exact: true });
  await expect(button).toBeVisible();
  await page.waitForTimeout(PROMPT_SETTLE_MS + 50);
  await button.click();
}

export async function closeTable(t: Table): Promise<void> {
  t.host.close();
  await t.guest.context.close();
}

export { expect };

/** Both seats keep their opening hands (the browser seat by clicking Keep). */
/**
 * Ben keeps in the browser, and this waits until the server has his keep. The
 * host can't see it (the server hides another seat's opening from a seat still
 * deciding), and its revision also moves for other reasons, so the proof is
 * Ben's own view: his opening shows him waiting, or the opening is over.
 * (The host's own keep after it is never stale: a simultaneous answer only
 * needs the host's own decision unchanged.)
 */
export async function guestKeeps(t: Table): Promise<void> {
  const page = t.guest.page;
  const dialog = page.getByRole("dialog", { name: "Opening hand" });
  await dialog.getByRole("button", { name: "Keep" }).click();
  const waiting = page.getByText(/^Waiting for /);
  await expect
    .poll(async () => (await waiting.first().isVisible()) || !(await dialog.isVisible()), { message: "Ben's keep" })
    .toBe(true);
}

export async function keepBoth(t: Table): Promise<void> {
  await guestKeeps(t);
  await t.host.play({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
  await t.host.until("the first turn", () => t.host.state?.waiting_for.type !== "MulliganDecision");
}

/** A sandbox game past the opening, the host on the play. */
export async function sandboxGame(
  browser: Browser,
  server: RunningServer,
  guestDeck: DeckList,
  opts: { hostDeck?: DeckList; match?: "Bo1" | "Bo3"; decklists?: "Open" | "Closed"; assist?: Assist; workspace?: FakeWorkspace; format?: Format } = {},
): Promise<Table> {
  const t = await openTable(browser, server, { hostDeck: opts.hostDeck ?? guestDeck, guestDeck, sandbox: true, match: opts.match, decklists: opts.decklists, assist: opts.assist, workspace: opts.workspace, format: opts.format });
  try {
    await choosePlayFirst(t, false);
    await keepBoth(t);
    return t;
  } catch (error) {
    await closeTable(t);
    throw error;
  }
}

/** Sandbox: move the game to `phase` of `active`'s turn. */
export async function setPhase(t: Table, phase: string, active: number): Promise<void> {
  await t.host.debug({ type: "SetPhase", data: { phase, active_player: active } });
  await t.host.until(`${phase}`, () => t.host.state?.phase === phase);
}

/** Sandbox: put `count` copies of a card into a zone, without entry effects unless `etb`. */
export async function create(t: Table, name: string, owner: number, zone: "Hand" | "Battlefield" | "Library" | "Graveyard", count = 1, etb = false): Promise<number[]> {
  const before = new Set(t.host.objectsNamed(name).map((o) => o.id));
  // Where the host sees the card, wait for it: the revision the debug action
  // waits on can move for another update just before this one lands. A library
  // is hidden from its owner too, so a card put there is never seen.
  const seen = zone === "Battlefield" || zone === "Graveyard" || (zone === "Hand" && owner === t.host.player);
  for (let i = 0; i < count; i++) {
    await t.host.debug({
      type: "CreateCard",
      data: { card_name: name, owner, zone, count: 1, attach_to: null, run_etb: etb, nonlegendary: false, creation_kind: "Card" },
    });
    if (seen) await t.host.until(`${name} created`, () => t.host.objectsNamed(name).filter((o) => !before.has(o.id)).length > i);
  }
  // Hidden zones of the browser seat are not in the host's view; the ids come back only where the host can see them.
  return t.host.objectsNamed(name).filter((o) => !before.has(o.id)).map((o) => o.id);
}

/** The protocol seat casts a card from its hand the way the engine offers it (auto-paid), keeping priority afterwards. */
export async function hostCasts(t: Table, objectId: number): Promise<void> {
  const cast = t.host.legal.find((a) => a.type === "CastSpell" && (a.data as { object_id: number }).object_id === objectId);
  if (!cast) throw new Error(`the engine offers no cast of ${objectId}: ${JSON.stringify(t.host.legal).slice(0, 400)}`);
  await t.host.play(cast);
}

/** The table's main button (bottom right), by what it says. */
export function mainButton(page: Page, text: string): Locator {
  return page.getByRole("button", { name: text, exact: true });
}

/**
 * Presses Pay while paying by hand. Pay is the main button, which drops a
 * press in its first 400 ms (the guard against a double press on "Cast X"
 * landing on Pay), so a test waits that out the way a player's hand does.
 */
export async function pressPay(page: Page): Promise<void> {
  const pay = mainButton(page, "Pay");
  await expect(pay).toBeVisible();
  await page.waitForTimeout(500);
  await pay.click();
}

/** The browser seat picks `name` up from its hand and casts it (or plays the land) with the main button. */
export async function castFromHand(page: Page, name: string, verb: "Cast" | "Play" = "Cast"): Promise<void> {
  const card = page.locator(".tt-hand").getByRole("button", { name, exact: true }).first();
  await expect(card).toBeVisible();
  await page.waitForTimeout(500);
  await card.click();
  const cast = mainButton(page, `${verb} ${name}`);
  await expect(cast).toBeVisible();
  await page.waitForTimeout(500);
  await cast.click();
}

/**
 * Marks a test that reproduces a known, unfixed bug: it passes while the bug
 * is there and is reported as an unexpected pass once the fix lands, so the
 * marker comes off with the fix. E2E_SHOW_KNOWN=1 runs them as plain tests,
 * to see each failure's message.
 */
export function knownBug(reason: string): void {
  if (process.env.E2E_SHOW_KNOWN === "1") return;
  test.fail(true, `Known bug: ${reason}`);
}

/** The browser seat's card (alone or in a pile) that shows object `id`. */
export function cardShowing(page: Page, id: number): Locator {
  return page.locator(`[data-object-id="${id}"], [data-motion-members~="${id}"]`).first();
}

/**
 * Pass with the browser seat's main button whenever it has priority, until
 * `done` holds. Its labels vary ("Pass", "Resolve", "To combat"), so it is
 * found by its place: the button beside the "More ways to pass" arrow.
 */
export async function browserPassesUntil(t: Table, what: string, done: () => boolean, ms = 20_000): Promise<void> {
  const deadline = Date.now() + ms;
  while (!done()) {
    if (Date.now() > deadline) throw new Error(`timed out passing until ${what}; waiting_for=${JSON.stringify(t.host.state?.waiting_for)}`);
    if (t.host.waitingSeat() === t.me && t.host.state?.waiting_for.type === "Priority") {
      const corner = t.guest.page.getByRole("button", { name: "More ways to pass" }).locator("xpath=preceding-sibling::button[1]");
      await corner.click({ timeout: 2_000 }).catch(() => undefined);
      await t.guest.page.waitForTimeout(450);
    } else if (t.host.mine() && t.host.state?.waiting_for.type === "Priority") {
      await t.host.play({ type: "PassPriority" }).catch(() => undefined);
    } else {
      await t.host.until(what, () => done() || t.host.waitingSeat() !== null, 2_000).catch(() => undefined);
      // `until` can answer at once: without a pause this loop would keep the
      // host seat from reading the update that ends it.
      await t.guest.page.waitForTimeout(50);
    }
  }
}
