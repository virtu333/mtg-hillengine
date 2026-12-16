import { test } from "@playwright/test";

import { cardShowing, closeTable, create, expect, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Board themes: the room behind the table. Whatever the board, the table must
 * take every click it took on Felt, the room must hold still unless Motion is
 * Full, and the room's sound must not break the game.
 */

const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

async function openSettings(page: import("@playwright/test").Page): Promise<void> {
  if (await page.getByRole("dialog", { name: "Settings" }).isVisible()) return;
  await page.getByRole("button", { name: "Game menu" }).click();
  await page.getByRole("menuitem", { name: "Settings" }).click();
}

/** Picks a board in table Settings and leaves the sheet open. */
async function pickBoard(page: import("@playwright/test").Page, name: string): Promise<void> {
  await openSettings(page);
  await page.getByRole("radio", { name, exact: true }).click();
}

test.describe("board themes", () => {
  test("every board leaves cards, piles and buttons clickable", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      const [land] = await create(t, "Forest", t.me, "Battlefield", 1);
      for (const name of ["Grid", "Temple", "Night sky", "Forest", "Felt"]) {
        await pickBoard(page, name);
        await page.keyboard.press("Escape");
        await expect(page.getByRole("dialog", { name: "Settings" })).toHaveCount(0);
        const id = { Grid: "grid", Temple: "temple", "Night sky": "night", Forest: "forest", Felt: "felt" }[name];
        await expect(page.locator(".tt").first()).toHaveAttribute("data-board", id!);
        // What sits under the middle of a card, the main button and the menu button is that control, not the room.
        for (const target of [cardShowing(page, land), page.getByRole("button", { name: "Game menu" }), page.getByRole("button", { name: "More ways to pass" })]) {
          const box = await target.boundingBox();
          expect(box, `${name}: control on screen`).not.toBeNull();
          const hit = await page.evaluate(([x, y]) => {
            const el = document.elementFromPoint(x, y);
            return el ? { inRoom: el.closest(".tt-board") !== null, inStage: el.closest(".tt-stage") !== null } : null;
          }, [box!.x + box!.width / 2, box!.y + box!.height / 2]);
          expect(hit, `${name}: hit test`).toEqual({ inRoom: false, inStage: true });
        }
      }
      // A real click still works on a themed board: tapping the Forest for mana.
      await pickBoard(page, "Grid");
      await page.keyboard.press("Escape");
      await cardShowing(page, land).click();
      await t.host.until("the Forest tapped", () => t.host.state?.objects[String(land)]?.tapped === true);
    } finally {
      await closeTable(t);
    }
  });

  test("the room moves only at Motion: Full, and its sound starts and stops cleanly", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      const errors: string[] = [];
      // The test server is plain http, which one unrelated client feature reports as an error.
      page.on("pageerror", (e) => { if (!/secure connection/.test(e.message)) errors.push(e.message); });
      // Count sound sources the page starts and never stops: a room left playing shows here.
      await page.evaluate(() => {
        const w = window as unknown as { __live: number };
        w.__live = 0;
        const stopped = new WeakSet<object>();
        // AudioBufferSourceNode has its own start(); oscillators use the shared one.
        for (const proto of [AudioScheduledSourceNode.prototype, AudioBufferSourceNode.prototype]) {
          const start = proto.start;
          proto.start = function (this: AudioScheduledSourceNode, ...args: number[]) {
            w.__live++;
            return start.apply(this, args as []);
          };
        }
        const proto = AudioScheduledSourceNode.prototype;
        const stop = proto.stop;
        proto.stop = function (this: AudioScheduledSourceNode, ...args: number[]) {
          if (!stopped.has(this)) {
            stopped.add(this);
            w.__live--;
          }
          return stop.apply(this, args as []);
        };
      });
      const live = () => page.evaluate(() => (window as unknown as { __live: number }).__live);
      await pickBoard(page, "Night sky");
      const motion = page.getByRole("group", { name: "Motion" });
      const running = () => page.evaluate(() =>
        Array.from(document.querySelectorAll(".tt-board .tb-amb")).filter((el) => getComputedStyle(el).animationName !== "none").length);

      await motion.getByRole("button", { name: "Full" }).click();
      expect(await running()).toBeGreaterThan(0);
      await motion.getByRole("button", { name: "Off" }).click();
      expect(await running()).toBe(0);
      await motion.getByRole("button", { name: "Reduced" }).click();
      expect(await running()).toBe(0);
      await motion.getByRole("button", { name: "Full" }).click();
      expect(await running()).toBeGreaterThan(0);

      const sound = page.getByRole("group", { name: "Board sound" }).getByRole("button", { name: "On" });
      await sound.click();
      await expect(sound).toHaveAttribute("aria-pressed", "true");
      await expect.poll(live).toBeGreaterThan(0);
      // Switching boards with the sound on rebuilds the room; back to Felt, nothing is left playing.
      for (let i = 0; i < 3; i++) {
        await page.getByRole("radio", { name: "Forest", exact: true }).click();
        await page.getByRole("radio", { name: "Grid", exact: true }).click();
      }
      await expect.poll(live).toBeGreaterThan(0);
      await page.getByRole("radio", { name: "Felt", exact: true }).click();
      await expect(page.getByRole("group", { name: "Board sound" })).toHaveCount(0);
      await expect.poll(live).toBe(0);
      expect(errors).toEqual([]);
    } finally {
      await closeTable(t);
    }
  });
});
