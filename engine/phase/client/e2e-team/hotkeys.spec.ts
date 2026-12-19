import { test, type Page } from "@playwright/test";

import { browserPassesUntil, cardShowing, closeTable, create, expect, hostCasts, mainButton, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/**
 * The table's keys for passing and deciding (hotkeys design, 2026-12-15):
 * Space passes when let go; held, it keeps passing (the whole stack, or until
 * the opponent acts); Shift + held Space passes the turn even if they act; Esc
 * stops a held pass; Enter only confirms; S opens Stops; ? lists the keys; Z
 * asks for a takeback.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/**
 * Past the table's settle wait for a new window (a press sooner is ignored on
 * purpose). The browser gets each update later than Ana's socket does, so the
 * wait counts from when the browser shows the window, with room to spare.
 */
const SETTLE = 900;

async function holdSpace(page: Page, ms: number, shift = false): Promise<void> {
  if (shift) await page.keyboard.down("Shift");
  await page.keyboard.down(" ");
  await page.waitForTimeout(ms);
  await page.keyboard.up(" ");
  if (shift) await page.keyboard.up("Shift");
}

/** Ana's passing loops still going: a failed test leaves one behind, so each test ends them. */
const loops = new Set<() => Promise<void>>();
test.afterEach(async () => {
  await Promise.all([...loops].map((stop) => stop()));
});

/**
 * Ana passes whenever she has priority, until stopped. `act` runs first; when
 * it returns true she has acted herself, or holds priority, and does not pass.
 * Every turn of the loop waits at least a moment, so it can never spin.
 */
function hostKeepsPassing(t: Table, act?: () => Promise<boolean>): { stop: () => Promise<void> } {
  let running = true;
  const loop = (async () => {
    while (running) {
      const revision = t.host.revision;
      if (t.host.mine() && t.host.state?.waiting_for.type === "Priority") {
        const acted = act ? await act().catch(() => false) : false;
        if (!acted) await t.host.play({ type: "PassPriority" }).catch(() => undefined);
      }
      if (!running) break;
      // Wait for the game to move (or a moment) before looking again.
      await t.host.until("a change", () => !running || t.host.revision > revision, 500).catch(() => undefined);
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  })();
  const stop = async () => {
    running = false;
    loops.delete(stop);
    await loop;
  };
  loops.add(stop);
  return { stop };
}

/** Ana casts two rituals on her own turn and passes: Ben has priority with both on the stack. */
async function twoSpellsForBen(t: Table): Promise<void> {
  const { host } = t;
  await setPhase(t, "PreCombatMain", host.player);
  await create(t, "Mountain", host.player, "Battlefield", 4);
  const [desperate] = await create(t, "Desperate Ritual", host.player, "Hand");
  const [pyretic] = await create(t, "Pyretic Ritual", host.player, "Hand");
  await hostCasts(t, desperate);
  await hostCasts(t, pyretic);
  await host.play({ type: "PassPriority" });
  await host.until("Ben's priority", () => host.waitingSeat() === t.me);
  expect(host.state!.stack).toHaveLength(2);
  // The browser shows the window: the settle wait counts from here.
  await expect(mainButton(t.guest.page, "Resolve")).toBeEnabled();
}

/** Ben's own first main phase, Ana with untapped Mountains and a Desperate Ritual in hand. */
async function bensTurn(t: Table): Promise<number> {
  const { host } = t;
  await create(t, "Mountain", host.player, "Battlefield", 2);
  const [ritual] = await create(t, "Desperate Ritual", host.player, "Hand");
  await setPhase(t, "PreCombatMain", t.me);
  await host.until("Ben's priority", () => host.waitingSeat() === t.me);
  // The settle wait counts from when the browser shows Ben's main phase. The
  // main button is enabled before that too (waiting on Ana in her upkeep), so
  // waiting for it alone can start the count early, and on a slow runner the
  // press then lands inside the settle and is ignored.
  await expect(mainButton(t.guest.page, "To combat")).toBeEnabled();
  await t.guest.page.waitForTimeout(SETTLE);
  return ritual;
}

test.describe("passing with Space", () => {
  test("Space passes once, when it is let go", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await twoSpellsForBen(t);
      const ana = hostKeepsPassing(t, async () => host.state!.stack.length === 0);
      await page.waitForTimeout(SETTLE);
      // Down: nothing yet (a press is answered on release, so it can become a hold).
      await page.keyboard.down(" ");
      await page.waitForTimeout(300);
      expect(host.state!.stack).toHaveLength(2);
      expect(host.waitingSeat()).toBe(t.me);
      await page.keyboard.up(" ");
      // One pass: Pyretic Ritual resolves, Ana passes again, and Ben is asked about the other one.
      await host.until("one spell resolved", () => host.state!.stack.length === 1 && host.waitingSeat() === t.me);
      await page.waitForTimeout(1_000);
      expect(host.state!.stack).toHaveLength(1);
      expect(host.waitingSeat()).toBe(t.me);
      await ana.stop();
    } finally {
      await closeTable(t);
    }
  });

  test("holding Space with a stack resolves all of it, and stops there", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      await twoSpellsForBen(t);
      // Ana passes on every spell; Ben presses nothing after the hold.
      const ana = hostKeepsPassing(t, async () => host.state!.stack.length === 0);
      await guest.page.waitForTimeout(SETTLE);
      await holdSpace(guest.page, 800);
      await host.until("the stack resolved", () => host.state!.stack.length === 0, 15_000);
      await ana.stop();
      // The run ended with the stack: Ana's turn goes on in her main phase.
      expect(host.state!.phase).toBe("PreCombatMain");
      expect(host.state!.active_player).toBe(host.player);
    } finally {
      await closeTable(t);
    }
  });

  test("holding Space passes until they act: Ana's spell in Ben's end step stops it", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const ritual = await bensTurn(t);
      let cast = false;
      const ana = hostKeepsPassing(t, async () => {
        if (cast || host.state!.phase !== "End" || host.state!.stack.length > 0) return false;
        cast = true;
        await hostCasts(t, ritual);
        await host.play({ type: "PassPriority" });
        return true;
      });
      await holdSpace(guest.page, 800);
      // Ben's own stops (main 2) and steps pass by themselves, up to Ana's spell.
      await host.until("Ana's spell, Ben to answer", () => cast && host.state!.stack.length === 1 && host.waitingSeat() === t.me, 30_000);
      await ana.stop();
      await guest.page.waitForTimeout(1_500);
      expect(host.state!.stack).toHaveLength(1);
      expect(host.waitingSeat()).toBe(t.me);
      await expect(mainButton(guest.page, "Resolve")).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });

  test("a long press on Resolve does what holding Space does, and its release sends nothing more", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await twoSpellsForBen(t);
      const ana = hostKeepsPassing(t, async () => host.state!.stack.length === 0);
      await page.waitForTimeout(SETTLE);
      const resolve = mainButton(page, "Resolve");
      const box = (await resolve.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.waitForTimeout(800);
      await page.mouse.up();
      await host.until("the stack resolved", () => host.state!.stack.length === 0, 15_000);
      await page.waitForTimeout(1_000);
      await ana.stop();
      expect(host.state!.phase).toBe("PreCombatMain");
      expect(host.state!.active_player).toBe(host.player);
    } finally {
      await closeTable(t);
    }
  });

  test("Shift + holding Space passes the turn even when they act", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const ritual = await bensTurn(t);
      const benTurn = host.state!.turn_number;
      let cast = false;
      const ana = hostKeepsPassing(t, async () => {
        if (cast || host.state!.phase !== "End" || host.state!.stack.length > 0) return false;
        cast = true;
        await hostCasts(t, ritual);
        await host.play({ type: "PassPriority" });
        return true;
      });
      await holdSpace(guest.page, 800, true);
      await host.until("Ana's turn", () => host.state!.turn_number > benTurn, 30_000);
      await ana.stop();
      expect(cast).toBe(true);
      expect(host.state!.active_player).toBe(host.player);
    } finally {
      await closeTable(t);
    }
  });

  test("Esc while Space is still going down cancels the press: no hold, no pass", async ({ browser }) => {
    // Outside review 2026-12-15: Esc 220 ms into a hold left the hold timer
    // running, and the held pass started anyway.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await twoSpellsForBen(t);
      await page.waitForTimeout(SETTLE);
      await page.keyboard.down(" ");
      await page.waitForTimeout(220);
      await page.keyboard.press("Escape");
      await page.waitForTimeout(600);
      await page.keyboard.up(" ");
      await page.waitForTimeout(1_000);
      expect(host.state!.stack).toHaveLength(2);
      expect(host.waitingSeat()).toBe(t.me);
      await expect(page.getByRole("button", { name: /Resolving the stack/ })).toBeHidden();
    } finally {
      await closeTable(t);
    }
  });

  test("Esc stops a held pass: Ben stops again at his own main 2", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await bensTurn(t);
      // Ana does not answer yet, so the held pass is still running when Ben stops it.
      await holdSpace(page, 800);
      await host.until("Ana's priority", () => host.mine());
      const pill = page.getByRole("button", { name: /Passing until .* acts/ });
      await expect(pill).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(pill).toBeHidden();
      const ana = hostKeepsPassing(t);
      // Without a held pass, Ben answers the (empty) attack step himself.
      await host.until("Ben's attack step", () => host.state!.waiting_for.type === "DeclareAttackers", 20_000);
      await page.waitForTimeout(SETTLE);
      await mainButton(page, "No attacks").click();
      await host.until("Ben's main 2", () => host.state!.phase === "PostCombatMain" && host.waitingSeat() === t.me, 20_000);
      await page.waitForTimeout(1_500);
      await ana.stop();
      expect(host.state!.phase).toBe("PostCombatMain");
      expect(host.waitingSeat()).toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });
});

test.describe("deciding and other keys", () => {
  test("Enter never passes, and confirms the attack", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const [bear] = await create(t, "Grizzly Bears", t.me, "Battlefield");
      await host.debug({ type: "SetSummoningSickness", data: { object_id: bear, sick: false } });
      await bensTurn(t);
      await page.keyboard.press("Enter");
      await page.waitForTimeout(1_000);
      expect(host.state!.phase).toBe("PreCombatMain");
      expect(host.waitingSeat()).toBe(t.me);

      await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
      await page.waitForTimeout(SETTLE);
      await cardShowing(page, bear).click();
      await page.waitForTimeout(SETTLE);
      await page.keyboard.press("Enter");
      await host.until("attackers declared", () => host.state?.waiting_for.type !== "DeclareAttackers");
      const attackers = (host.state!.combat as { attackers?: Array<{ object_id: number }> } | null)?.attackers ?? [];
      expect(attackers.map((a) => a.object_id)).toEqual([bear]);
    } finally {
      await closeTable(t);
    }
  });

  test("a picked-up card: Space neither passes nor plays it, Enter plays it", async ({ browser }) => {
    // Hotkeys with the pick-up flow (PR 144): while a hand card is up, the
    // main button plays it and Enter presses that; Space passes nothing.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await bensTurn(t);
      const lands = () => host.objectsNamed("Mountain", "Battlefield").filter((o) => o.controller === t.me).length;
      const before = lands();
      await page.locator(".tt-hand [data-object-id]").first().click();
      await expect(mainButton(page, "Play Mountain")).toBeVisible();
      await page.waitForTimeout(SETTLE);
      await page.keyboard.press(" ");
      await page.waitForTimeout(1_000);
      expect(host.state!.phase).toBe("PreCombatMain");
      expect(host.waitingSeat()).toBe(t.me);
      expect(lands()).toBe(before);
      await page.keyboard.press("Enter");
      await host.until("the land played", () => lands() === before + 1);
      expect(host.state!.phase).toBe("PreCombatMain");
    } finally {
      await closeTable(t);
    }
  });

  test("S opens Stops on the current step; arrows move, Space switches a step and does not pass", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await bensTurn(t);
      await page.keyboard.press("s");
      const stops = page.getByRole("dialog", { name: "Stops" });
      await expect(stops).toBeVisible();
      // Focus starts on Main, on Ben's row (his turn).
      const focused = page.locator(":focus");
      await expect(focused).toHaveText("Main");
      await page.keyboard.press("ArrowRight");
      await expect(focused).toHaveText("Combat");
      const before = await focused.getAttribute("aria-pressed");
      await page.keyboard.press(" ");
      await expect(focused).toHaveAttribute("aria-pressed", before === "true" ? "false" : "true");
      // Long enough for a pass to have reached the server, had one been sent.
      await page.waitForTimeout(1_000);
      expect(host.state!.phase).toBe("PreCombatMain");
      expect(host.waitingSeat()).toBe(t.me);
      await page.keyboard.press("s");
      await expect(stops).toBeHidden();
    } finally {
      await closeTable(t);
    }
  });

  test("with Stops open, Space never passes, even after a click on the sheet's background", async ({ browser }) => {
    // Outside review 2026-12-16: a click on the Stops sheet away from its
    // buttons left focus on the page, and Space then resolved a spell.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await twoSpellsForBen(t);
      await page.waitForTimeout(SETTLE);
      await page.keyboard.press("s");
      const stops = page.getByRole("dialog", { name: "Stops" });
      await expect(stops).toBeVisible();
      // The sheet's own padding: inside it, on no button.
      await stops.click({ position: { x: 4, y: 4 } });
      await expect(stops).toBeVisible();
      await page.keyboard.press(" ");
      await holdSpace(page, 800);
      await page.waitForTimeout(1_000);
      expect(host.state!.stack).toHaveLength(2);
      expect(host.waitingSeat()).toBe(t.me);
      await expect(stops).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });

  test("opening Stops while Space is going down cancels the press: no pass on release", async ({ browser }) => {
    // Outside review 2026-12-16: Space down, S, Space up resolved a spell
    // with the Stops sheet open.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await twoSpellsForBen(t);
      await page.waitForTimeout(SETTLE);
      await page.keyboard.down(" ");
      await page.waitForTimeout(150);
      await page.keyboard.press("s");
      await expect(page.getByRole("dialog", { name: "Stops" })).toBeVisible();
      await page.waitForTimeout(600);
      await page.keyboard.up(" ");
      await page.waitForTimeout(1_000);
      expect(host.state!.stack).toHaveLength(2);
      expect(host.waitingSeat()).toBe(t.me);
      await expect(page.getByRole("button", { name: /Resolving the stack/ })).toBeHidden();
    } finally {
      await closeTable(t);
    }
  });

  test("? shows the keys, Esc closes them", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      await bensTurn(t);
      await page.keyboard.press("?");
      const keys = page.getByRole("dialog", { name: "Keys" });
      await expect(keys).toBeVisible();
      await expect(keys).toContainText("Hold Space");
      // Outside review 2026-12-15: Space passed priority behind the open sheet.
      await page.keyboard.press(" ");
      await page.waitForTimeout(1_000);
      expect(t.host.state!.phase).toBe("PreCombatMain");
      expect(t.host.waitingSeat()).toBe(t.me);
      if (await keys.isHidden()) await page.keyboard.press("?");
      await expect(keys).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(keys).toBeHidden();
      await page.waitForTimeout(1_000);
      expect(t.host.state!.phase).toBe("PreCombatMain");
      expect(t.host.waitingSeat()).toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });

  test("Z asks Ana for a takeback", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await twoSpellsForBen(t);
      await page.waitForTimeout(SETTLE);
      await page.keyboard.press(" ");
      await host.until("Ana's priority", () => host.mine());
      await page.keyboard.press("z");
      await host.until("a takeback request", () => host.seen.includes("TakebackRequested"));
    } finally {
      await closeTable(t);
    }
  });
});
