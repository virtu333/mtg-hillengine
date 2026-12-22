import { test, type BrowserContext, type Page } from "@playwright/test";

import { openBrowserSeat } from "./harness/browser";
import { browserPassesUntil, closeTable, create, expect, hostCasts, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/**
 * Whose turn it is and the way to take back a play, both on the table where a
 * player looks (Dave, 2026-12-16): the turn shows as a gold dot and lit step
 * on your turn and a blue one on theirs, on the step strip and on the active
 * player's plate; Take back sits beside the main button where table help
 * allows it, as an undo in a game on this device and a request to the
 * opponent in a teammate game. While the game waits on the opponent, a held
 * Space or a held press on the main button sets up a held pass.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** Past the table's settle wait for a new window (a press sooner is ignored on purpose). */
const SETTLE = 900;

/** Ana passes whenever she has priority until stopped. */
function hostKeepsPassing(t: Table): () => Promise<void> {
  let running = true;
  const loop = (async () => {
    while (running) {
      const revision = t.host.revision;
      const waiting = t.host.state?.waiting_for;
      if (t.host.mine() && waiting?.type === "Priority") {
        await t.host.play({ type: "PassPriority" }).catch(() => undefined);
      } else if (t.host.mine() && waiting?.type === "DiscardToHandSize") {
        // Her cleanup after a full turn's draw.
        const { cards, count } = waiting.data as { cards: number[]; count: number };
        await t.host.play({ type: "SelectCards", data: { cards: cards.slice(0, count) } }).catch(() => undefined);
      }
      if (!running) break;
      await t.host.until("a change", () => !running || t.host.revision > revision, 500).catch(() => undefined);
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  })();
  return async () => {
    running = false;
    await loop;
  };
}

/** The plate (life, name) of the player named `name`. */
function plate(page: Page, name: string) {
  return page.locator(".tt-plate").filter({ has: page.locator(".tt-name", { hasText: name }) });
}

/** The table shows `side`'s turn: the label's dot, the strip, and the lit step's colour (retried: it fades in). */
async function expectTurnShown(page: Page, side: "mine" | "theirs"): Promise<void> {
  await expect(page.locator(".tt-turn").first()).toHaveAttribute("data-turn", side);
  await expect(page.locator(".tt-strip").first()).toHaveAttribute("data-turn", side);
  // The current step is underlined in the colour of whose turn it is.
  await expect.poll(() => page.locator(".tt-strip .tt-stp.cur").first().evaluate((el) => getComputedStyle(el, "::after").backgroundColor)).toBe(side === "mine" ? GOLD : THEIR_BLUE);
}

const GOLD = "rgb(242, 193, 78)";
const THEIR_BLUE = "rgb(141, 180, 232)";

test.describe("whose turn", () => {
  test("the strip and the active player's plate say whose turn it is, and follow the turn", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    const stopAna = hostKeepsPassing(t);
    try {
      const { host, guest } = t;
      const page = guest.page;
      // Ana is on the play: her turn 1.
      await expect(page.locator(".tt-turn").first()).toHaveText("Ana's turn 1");
      await expectTurnShown(page, "theirs");
      await expect(plate(page, "Ana").locator(".tt-turn-dot")).toHaveCount(1);
      await expect(plate(page, "Ben").locator(".tt-turn-dot")).toHaveCount(0);

      // Ben passes through Ana's turn until his own begins.
      await browserPassesUntil(t, "Ben's turn", () => host.state?.active_player === t.me);
      await expect(page.locator(".tt-turn").first()).toHaveText("Your turn 2");
      await expectTurnShown(page, "mine");
      await expect(plate(page, "Ben").locator(".tt-turn-dot")).toHaveCount(1);
      await expect(plate(page, "Ana").locator(".tt-turn-dot")).toHaveCount(0);
    } finally {
      await stopAna();
      await closeTable(t);
    }
  });
});

test.describe("taking back a play in a teammate game", () => {
  test("Take back asks Ana, and her yes puts Ben's pass back", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      const takeBack = page.getByRole("button", { name: /Ask for a takeback/ });
      await expect(takeBack).toBeVisible();
      // It sits clear of the hand (review: a pill beside the main button covered the rightmost cards).
      const box = (await takeBack.boundingBox())!;
      for (const card of await page.locator(".tt-hand .tt-card").all()) {
        const c = (await card.boundingBox())!;
        const overlaps = box.x < c.x + c.width && c.x < box.x + box.width && box.y < c.y + c.height && c.y < box.y + box.height;
        expect(overlaps, "Take back overlaps a hand card").toBe(false);
      }
      await page.waitForTimeout(SETTLE);
      // Ben passes in his main phase: the game moves on.
      await page.locator("[data-main-button]").click();
      await host.until("the game to move on", () => host.waitingSeat() !== t.me || host.state?.phase !== "PreCombatMain");
      await takeBack.click();
      await host.until("a takeback request", () => host.seen.includes("TakebackRequested"));
      // The button let go of focus, so no key can press it again by accident.
      expect(await takeBack.evaluate((el) => el === document.activeElement)).toBe(false);
      expect(guest.sent.filter((type) => type === "RequestTakeback")).toHaveLength(1);
      host.send({ type: "RespondTakeback", data: { approve: true } });
      await host.until("Ben's main phase again", () => host.state?.phase === "PreCombatMain" && host.waitingSeat() === t.me);
      await expect(page.locator("[data-main-button]")).not.toHaveText(/^Waiting/);
    } finally {
      await closeTable(t);
    }
  });

  test("with table help off, there is no Take back and Z asks nothing", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck, { assist: "Rehearsal" });
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      await expect(page.locator("[data-main-button]")).not.toHaveText(/^Waiting/);
      await expect(page.locator("[data-takeback]")).toHaveCount(0);
      await page.waitForTimeout(SETTLE);
      await page.keyboard.press("z");
      await page.waitForTimeout(1_000);
      // Checked on what the browser sent (the server would refuse a request
      // in silence): a pass after Z is seen going out, a request is not.
      const before = guest.sent.length;
      await page.keyboard.press(" ");
      await host.until("Ben's pass", () => host.waitingSeat() !== t.me || host.state?.phase !== "PreCombatMain");
      await expect.poll(() => guest.sent.length).toBeGreaterThan(before);
      expect(guest.sent).not.toContain("RequestTakeback");
      // The turn still shows.
      await expect(page.locator(".tt-turn").first()).toHaveText(/^Your turn/);
    } finally {
      await closeTable(t);
    }
  });
});

/** The browser's own engine reads the same cards the test server plays with. */
async function serveCards(context: BrowserContext): Promise<void> {
  const cards = `${buildDataDir()}/card-data.json`;
  await context.route("**/card-data.json", (route) => route.fulfill({ path: cards, contentType: "application/json" }));
}

/** Where a local game stands, as the table shows it: the turn and the lit step. */
async function position(page: Page): Promise<string> {
  const turn = (await page.locator(".tt-turn").first().textContent()) ?? "";
  const step = (await page.locator(".tt-strip .tt-stp.cur").first().textContent()) ?? "";
  return `${turn} / ${step}`;
}

test.describe("taking back a play in a game on this device", () => {
  test("Take back shows once there is a play to undo, and one click undoes one play", async ({ browser }) => {
    const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
    await serveCards(seat.context);
    try {
      const { page } = seat;
      await page.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(seat.deckName)}`);
      await page.waitForURL(/\/game\//);
      const hand = page.getByRole("dialog", { name: "Opening hand" });
      const first = page.getByRole("dialog", { name: "Who plays first" });
      const main = page.locator("[data-main-button]");
      await expect(hand.or(first)).toBeVisible({ timeout: 90_000 });
      // Ben draws first when he is asked (the roll may come after the hand
      // shows), and the bot takes the play when it chooses, so the passes
      // below fall in the bot's turn: priority windows only, no attack step.
      await expect(async () => {
        if (await first.isVisible()) await first.getByRole("button", { name: "Draw first" }).click();
        else if (await hand.isVisible()) await hand.getByRole("button", { name: "Keep" }).click();
        await expect(main).toBeVisible({ timeout: 1_000 });
      }).toPass({ timeout: 60_000 });
      await expect(page.locator(".tt-turn").first()).toHaveText("Bot's turn 1");

      const takeBack = page.getByRole("button", { name: /^Take back/ });
      await expect(main).toBeEnabled({ timeout: 30_000 });
      // Nothing played yet: nothing to take back.
      await expect(takeBack).toHaveCount(0);

      // Two passes, each one play the game can rewind. Each position is read
      // once the game is back with Ben (his main button live again), not on
      // the way there.
      // The bot's own passes come in bursts (Ben, bot, Ben again), so a
      // position counts once it has held for 2 s with Ben's button live.
      const settled = async (): Promise<string> => {
        let seen = "";
        await expect(async () => {
          // Ben's own window: the waiting button is live too (a hold sets up a pass), so read its words.
          await expect(main).not.toHaveText(/^Waiting/, { timeout: 1_000 });
          const now = await position(page);
          if (now !== seen) {
            seen = now;
            throw new Error(`still moving: ${now}`);
          }
        }).toPass({ intervals: [2_000], timeout: 30_000 });
        return seen;
      };
      // Passed with clicks on the main button, each once the position holds:
      // by then the button no longer looks dimmed, and it takes the click
      // (outside playtest, 2026-12-17: a button looked ready before it took clicks).
      const start = await settled();
      await expect(main).not.toHaveClass(/tt-arriving/);
      await main.click();
      await expect.poll(() => position(page)).not.toBe(start);
      const afterOne = await settled();
      await expect(takeBack).toBeVisible();
      await main.click();
      await expect.poll(() => position(page)).not.toBe(afterOne);
      const afterTwo = await settled();
      expect(afterTwo).not.toBe(afterOne);

      // A double-click takes back one play, not two, and its second click
      // picks nothing up from the hand.
      await takeBack.dblclick();
      await expect.poll(() => position(page)).toBe(afterOne);
      await page.waitForTimeout(1_000);
      expect(await position(page)).toBe(afterOne);
      await expect(page.locator(".tt-hand .tt-sel")).toHaveCount(0);

      // Z takes back the other; then there is nothing left to take back.
      await page.keyboard.press("z");
      await expect.poll(() => position(page)).toBe(start);
      await expect(takeBack).toHaveCount(0);
    } finally {
      await seat.context.close();
    }
  });
});

test.describe("setting up a held pass while waiting on the opponent", () => {
  /** Ana's first main phase, Ana holding priority: Ben's button says he waits. */
  async function waitingOnAna(t: Table): Promise<void> {
    await setPhase(t, "PreCombatMain", t.host.player);
    await t.host.until("Ana's priority", () => t.host.mine());
    await expect(t.guest.page.getByRole("button", { name: "Waiting for Ana" })).toBeVisible();
    await t.guest.page.waitForTimeout(SETTLE);
  }

  test("a held Space while waiting passes on through Ana's quiet turn and stops at Ben's own main phase; a tap does nothing", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      // A stop in Ben's upkeep: the old held pass ended with Ana's turn and
      // would stop there; "pass all" goes on to his main phase.
      await page.getByRole("button", { name: "Stops" }).click();
      const stops = page.getByRole("dialog", { name: "Stops" });
      const upkeep = stops.locator('[data-stop-row="0"][data-stop-col="0"]');
      await upkeep.click();
      await expect(upkeep).toHaveAttribute("aria-pressed", "true");
      await stops.getByRole("button", { name: "Done" }).click();
      await waitingOnAna(t);
      const pill = page.getByRole("button", { name: /Passing until Ana acts/ });
      // A tap while waiting sets nothing up and sends nothing.
      await page.keyboard.press(" ");
      await page.waitForTimeout(500);
      await expect(pill).toHaveCount(0);
      // Held: the run is set up while Ana still has priority.
      await page.keyboard.down(" ");
      await page.waitForTimeout(800);
      await page.keyboard.up(" ");
      await expect(pill).toBeVisible();
      expect(host.mine()).toBe(true);
      // Ana passes and does nothing else: every window of Ben's is passed
      // without a click, through the end of her turn ("pass all"), until
      // Ben's own turn reaches its main phase.
      const anaTurn = host.state!.turn_number;
      const stopAna = hostKeepsPassing(t);
      try {
        await host.until(
          "Ben's main phase on his own turn",
          () => host.state!.turn_number > anaTurn && host.state!.active_player === t.me
            && host.state!.phase === "PreCombatMain" && host.waitingSeat() === t.me,
          30_000,
        );
        await page.waitForTimeout(1_500);
        // It stopped there: Ben plays his turn.
        expect(host.state!.phase).toBe("PreCombatMain");
        expect(host.waitingSeat()).toBe(t.me);
        await expect(pill).toHaveCount(0);
      } finally {
        await stopAna();
      }
    } finally {
      await closeTable(t);
    }
  });

  test("Pass all, clicked in Ben's main phase, passes through Ana's quiet turn and stops at his next main phase", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      const passAll = page.getByRole("button", { name: "Pass all" });
      await expect(passAll).toBeVisible();
      await page.waitForTimeout(SETTLE);
      const benTurn = host.state!.turn_number;
      const stopAna = hostKeepsPassing(t);
      try {
        // A double-click: its second click lands where the run's own pill
        // appears, and must not stop the run it just started.
        await passAll.dblclick();
        await host.until(
          "Ben's main phase on his next turn",
          () => host.state!.turn_number > benTurn + 1 && host.state!.active_player === t.me
            && host.state!.phase === "PreCombatMain" && host.waitingSeat() === t.me,
          45_000,
        );
        await page.waitForTimeout(1_500);
        expect(host.state!.phase).toBe("PreCombatMain");
        expect(host.waitingSeat()).toBe(t.me);
        // The run is over and the pill is back for the next one.
        await expect(page.getByRole("button", { name: /Passing until Ana acts/ })).toHaveCount(0);
        await expect(passAll).toBeVisible();
      } finally {
        await stopAna();
      }
    } finally {
      await closeTable(t);
    }
  });

  test("a right-click on the bare table opens the passing menu there; Pass to end of turn ends with the turn", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      await page.waitForTimeout(SETTLE);
      const stage = (await page.locator(".tt-stage").boundingBox())!;
      const at = { x: stage.x + stage.width * 0.45, y: stage.y + stage.height * 0.25 };
      await page.mouse.click(at.x, at.y, { button: "right" });
      const menu = page.getByRole("menu");
      await expect(menu).toBeVisible();
      const box = (await menu.boundingBox())!;
      expect(Math.abs(box.x - at.x)).toBeLessThan(4);
      expect(Math.abs(box.y - at.y)).toBeLessThan(4);
      const benTurn = host.state!.turn_number;
      const stopAna = hostKeepsPassing(t);
      try {
        await menu.getByRole("menuitem", { name: /Pass to end of turn/ }).click();
        await expect(menu).toHaveCount(0);
        // The rest of Ben's turn passes; Ana's turn stops him at his first stop there (her upkeep).
        await host.until(
          "Ben's stop in Ana's upkeep",
          () => host.state!.turn_number === benTurn + 1 && host.state!.phase === "Upkeep" && host.waitingSeat() === t.me,
          30_000,
        );
        await expect(page.getByRole("button", { name: /Passing to end of turn/ })).toHaveCount(0);
      } finally {
        await stopAna();
      }
      // A right-click on a card still opens the card, not the menu.
      await page.locator(".tt-hand [data-object-id]").first().click({ button: "right" });
      await expect(page.locator(".tt-detail-back")).toBeVisible();
      await expect(page.getByRole("menu")).toHaveCount(0);
    } finally {
      await closeTable(t);
    }
  });

  test("a step clicked on the bar stops Ben there this turn only; Shift + hold passes Ana's spell and stops there", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await create(t, "Mountain", host.player, "Battlefield", 2);
      const [ritual] = await create(t, "Desperate Ritual", host.player, "Hand");
      await waitingOnAna(t);
      const end = page.locator('.tt-strip [data-step="End"]');
      // Steps already gone this turn can't be marked.
      await expect(page.locator('.tt-strip [data-step="Upkeep"]')).toBeDisabled();
      await end.click();
      await expect(end).toHaveAttribute("aria-pressed", "true");
      // F6: Shift + hold sets up a pass to the end of the turn, even if Ana acts.
      await page.keyboard.down("Shift");
      await page.keyboard.down(" ");
      await page.waitForTimeout(800);
      await page.keyboard.up(" ");
      await page.keyboard.up("Shift");
      await expect(page.getByRole("button", { name: /Passing to end of turn/ })).toBeVisible();
      const anaTurn = host.state!.turn_number;
      await hostCasts(t, ritual);
      const stopAna = hostKeepsPassing(t);
      try {
        await host.until(
          "Ben's stop in Ana's end step",
          () => host.state!.phase === "End" && host.waitingSeat() === t.me,
          30_000,
        );
        await page.waitForTimeout(1_500);
        // He passed over the ritual (it resolved) and stopped where he marked.
        expect(host.objectsNamed("Desperate Ritual", "Graveyard")).toHaveLength(1);
        expect(host.state!.turn_number).toBe(anaTurn);
        expect(host.state!.phase).toBe("End");
        expect(host.waitingSeat()).toBe(t.me);
        expect(host.state!.stack).toHaveLength(0);
        await expect(page.getByRole("button", { name: /Passing to end of turn/ })).toHaveCount(0);
      } finally {
        await stopAna();
      }
    } finally {
      await closeTable(t);
    }
  });

  test("the waiting button counts how long Ana has had the game, once it is a while", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await create(t, "Mountain", host.player, "Battlefield", 2);
      const [ritual] = await create(t, "Desperate Ritual", host.player, "Hand");
      await waitingOnAna(t);
      const clock = page.locator("[data-main-button] [data-wait-clock]");
      await expect(clock).toHaveCount(0);
      await expect(clock).toHaveText(/ · 0:1\d/, { timeout: 15_000 });
      // Ana acts: the count starts over, so it is hidden again.
      await hostCasts(t, ritual);
      await expect(clock).toHaveCount(0);
      expect(host.waitingSeat()).not.toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });

  test("a held press on the waiting button sets one up, and it stops when Ana casts a spell", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await create(t, "Mountain", host.player, "Battlefield", 2);
      const [ritual] = await create(t, "Desperate Ritual", host.player, "Hand");
      await waitingOnAna(t);
      const waiting = page.getByRole("button", { name: "Waiting for Ana" });
      const box = (await waiting.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.waitForTimeout(800);
      await page.mouse.up();
      const pill = page.getByRole("button", { name: /Passing until Ana acts/ });
      await expect(pill).toBeVisible();
      // Ana acts: Ben is asked about her spell, not passed over it.
      await hostCasts(t, ritual);
      await host.play({ type: "PassPriority" });
      await host.until("Ben's priority over the ritual", () => host.waitingSeat() === t.me && host.state!.stack.length === 1);
      await page.waitForTimeout(1_500);
      expect(host.waitingSeat()).toBe(t.me);
      expect(host.state!.stack).toHaveLength(1);
      await expect(pill).toHaveCount(0);
    } finally {
      await closeTable(t);
    }
  });
  // V0.9 review: an approved takeback left the approver's held pass going,
  // so it passed his windows on the restored board.
  test("Ana's takeback, approved, ends Ben's held pass, and his next window waits for him", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      // A stop in Ana's main phase: without the held pass, Ben stops there.
      // A held pass passes saved stops, so only its end keeps him there.
      await page.getByRole("button", { name: "Stops" }).click();
      const stops = page.getByRole("dialog", { name: "Stops" });
      const theirMain = stops.locator('[data-stop-row="1"][data-stop-col="2"]');
      await theirMain.click();
      await expect(theirMain).toHaveAttribute("aria-pressed", "true");
      await stops.getByRole("button", { name: "Done" }).click();
      await create(t, "Swamp", host.player, "Hand");
      await waitingOnAna(t);
      const land = host.legal.find((a) => a.type === "PlayLand");
      if (!land) throw new Error("Ana has no land to play");
      await host.play(land);
      await host.until("Ana's priority after her land", () => host.mine());
      await page.waitForTimeout(SETTLE);
      await page.keyboard.down(" ");
      await page.waitForTimeout(800);
      await page.keyboard.up(" ");
      const pill = page.getByRole("button", { name: /Passing until Ana acts/ });
      await expect(pill).toBeVisible();

      host.send({ type: "RequestTakeback" });
      await page.getByRole("button", { name: "Approve", exact: true }).click();
      await host.until("the takeback approved", () => host.seen.includes("TakebackResolved"));
      await expect(pill).toHaveCount(0);

      // Ana passes on the restored board: Ben is asked, not passed over.
      await host.until("Ana's priority on the restored board", () => host.mine());
      await host.play({ type: "PassPriority" });
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      await page.waitForTimeout(1_500);
      expect(host.waitingSeat()).toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });
});

/**
 * A takeback can't go back past hidden cards the asker has seen since (Dave,
 * 2026-12-18): a rollback puts the library back unshuffled, so the asker would
 * keep what a search, draw or look showed them. Going back into the search
 * itself is still a takeback like any other.
 */
test.describe("takebacks and hidden cards", () => {
  test("Ana may go back into her search, but not to before it", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      await setPhase(t, "PreCombatMain", host.player);
      await create(t, "Swamp", host.player, "Battlefield", 2);
      await create(t, "Forest", host.player, "Library");
      const [tutor] = await create(t, "Demonic Tutor", host.player, "Hand");
      await host.until("Ana's priority", () => host.mine());
      await hostCasts(t, tutor);
      const searching = () => host.mine() && host.state?.waiting_for.type === "SearchChoice";
      while (!searching()) {
        if (host.mine() && host.state?.waiting_for.type === "Priority") await host.play({ type: "PassPriority" });
        else await browserPassesUntil(t, "Ana's search", () => searching() || host.mine(), 10_000);
      }
      // A library is hidden from its owner too: the Forest's id shows only while she searches.
      const forest = host.objectsNamed("Forest", "Library")[0]?.id;
      if (forest === undefined) throw new Error("the Forest is not in view during the search");
      const pickForest = () => {
        const pick = host.legal.find((a) => a.type === "SelectCards" && JSON.stringify((a.data as { cards: number[] }).cards) === JSON.stringify([forest]));
        if (!pick) throw new Error(`no pick of the Forest: ${JSON.stringify(host.legal).slice(0, 400)}`);
        return pick;
      };
      await host.play(pickForest());
      await host.until("the Forest in Ana's hand", () => host.objectsNamed("Forest", "Hand").length === 1);

      // Back into the search: Ben is asked, and his yes puts it back.
      host.send({ type: "RequestTakeback" });
      await guest.page.getByRole("button", { name: "Approve", exact: true }).click();
      await host.until("the takeback approved", () => host.seen.includes("TakebackResolved"));
      await host.until("Ana searching again", searching);

      // Before the search: refused, and Ben is not asked.
      const refused = host.rejected.length;
      host.send({ type: "RequestTakeback" });
      await host.until("the refusal", () => host.rejected.length > refused);
      expect(JSON.stringify(host.rejected.at(-1))).toMatch(/seen hidden cards/);
      await guest.page.waitForTimeout(800);
      await expect(guest.page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
      expect(host.seen.filter((type) => type === "TakebackRequested")).toHaveLength(1);

      // The search goes on.
      await host.play(pickForest());
      await host.until("the Forest in Ana's hand again", () => host.objectsNamed("Forest", "Hand").length === 1);
    } finally {
      await closeTable(t);
    }
  });

  test("Ben's Take back after his draw is refused with the reason, and Ana is not asked", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      // Stops in Ben's upkeep and draw step, so he passes in one and is asked in the other.
      await page.getByRole("button", { name: "Stops" }).click();
      const stops = page.getByRole("dialog", { name: "Stops" });
      for (const col of [0, 1]) {
        const step = stops.locator(`[data-stop-row="0"][data-stop-col="${col}"]`);
        if ((await step.getAttribute("aria-pressed")) !== "true") await step.click();
        await expect(step).toHaveAttribute("aria-pressed", "true");
      }
      await stops.getByRole("button", { name: "Done" }).click();
      // From Ana's end step on to Ben's own turn 2 (the player on the play skips the draw on turn 1 only).
      await setPhase(t, "End", host.player);
      const inBensUpkeep = () => host.waitingSeat() === t.me && host.state?.phase === "Upkeep" && host.state?.active_player === t.me;
      // Both pass (Ben with his main button) until his upkeep stop.
      await browserPassesUntil(t, "Ben's upkeep", inBensUpkeep);
      await page.waitForTimeout(SETTLE);
      await page.locator("[data-main-button]").click();
      await host.until("Ana's priority in Ben's upkeep", () => host.mine());
      await host.play({ type: "PassPriority" });
      await host.until("Ben's priority in his draw step", () => host.waitingSeat() === t.me && host.state?.phase === "Draw");

      await page.getByRole("button", { name: /Ask for a takeback/ }).click();
      await expect(page.getByText(/seen hidden cards/)).toBeVisible();
      expect(guest.sent.filter((type) => type === "RequestTakeback")).toHaveLength(1);
      await page.waitForTimeout(800);
      expect(host.seen).not.toContain("TakebackRequested");
      expect(host.state?.phase).toBe("Draw");
    } finally {
      await closeTable(t);
    }
  });
});
