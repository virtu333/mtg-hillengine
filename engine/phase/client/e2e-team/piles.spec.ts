import { test } from "@playwright/test";

import { browserPassesUntil, cardShowing, closeTable, create, expect, knownBug, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Identical permanents drawn as one pile (×N). Whatever the drawing, a
 * player must be able to pick any number of them, and the one a prompt
 * names must be the one a click acts on.
 */

const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test.describe("piles of identical permanents", () => {
  test("Lotus Field: sacrificing two of three Forests from a pile", async ({ browser }) => {
    // Outside review 2026-12-15: every click on the pile toggled its first card,
    // so a second identical land could never be chosen.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      const forests = await create(t, "Forest", t.me, "Battlefield", 3);
      const [field] = await create(t, "Lotus Field", t.me, "Battlefield", 1, true);
      await browserPassesUntil(t, "the sacrifice choice", () => host.state?.waiting_for.type === "EffectZoneChoice");
      await expect(page.getByRole("button", { name: "Sacrifice (0/2)" })).toBeVisible();
      await page.waitForTimeout(1_000);
      // Two separate clicks on the Forests, the way a player picks two.
      await cardShowing(page, forests[0]).click();
      await expect(page.getByRole("button", { name: "Sacrifice (1/2)" })).toBeVisible();
      await page.waitForTimeout(600);
      knownBug("a pile click always picks its first card (playing-cards thread)");
      await cardShowing(page, forests[1]).click();
      await expect(page.getByRole("button", { name: "Sacrifice (2/2)" })).toBeVisible();
      await page.getByRole("button", { name: "Sacrifice (2/2)" }).click();
      await host.until("the sacrifice", () => host.state?.waiting_for.type !== "EffectZoneChoice");
      const left = Object.values(host.state!.objects).filter((o) => o.zone === "Battlefield" && o.controller === t.me).map((o) => o.name).sort();
      expect(left).toEqual(["Forest", "Lotus Field"]);
      expect(host.state!.objects[String(field)]?.zone).toBe("Battlefield");
    } finally {
      await closeTable(t);
    }
  });

  test("the Treasure an opponent's Abrade targets is the one a click sacrifices", async ({ browser }) => {
    // Outside review 2026-12-15 (PR 100 token piles): with two Treasures piled,
    // clicking the pile to sacrifice the targeted one sacrificed the other.
    const t = await sandboxGame(browser, server, deck, { hostDeck: { main: copies([60, "Mountain"]) } });
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", host.player);
      await host.debug({ type: "CreateToken", data: { request: { type: "Preset", data: { preset_id: TREASURE, owner: t.me } }, count: 2, run_etb: false } });
      const treasures = host.objectsNamed("Treasure", "Battlefield").map((o) => o.id).sort((a, b) => a - b);
      expect(treasures).toHaveLength(2);
      await create(t, "Mountain", host.player, "Battlefield", 2);
      const [abrade] = await create(t, "Abrade", host.player, "Hand");
      const cast = host.legal.find((a) => a.type === "CastSpell" && (a.data as { object_id: number }).object_id === abrade);
      expect(cast).toBeTruthy();
      await host.play(cast!);
      // Mode: destroy target artifact; target: the second Treasure.
      for (let i = 0; i < 4 && host.state!.waiting_for.type !== "Priority"; i++) {
        const wf = host.state!.waiting_for;
        const pick = host.legal.find((a) => JSON.stringify(a).includes(`${treasures[1]}`)) ?? host.legal.find((a) => /artifact/i.test(JSON.stringify(a))) ?? host.legal.at(-1);
        if (!pick) throw new Error(`no answer for ${wf.type}`);
        await host.play(pick);
      }
      await host.play({ type: "PassPriority" });
      await host.until("Ben's priority with Abrade on the stack", () => host.waitingSeat() === t.me);
      // Ben sacrifices the targeted Treasure for mana in response.
      await cardShowing(page, treasures[1]).click();
      await page.waitForTimeout(800);
      await browserPassesUntil(t, "Abrade to resolve", () => host.state!.stack.length === 0);
      const still = host.objectsNamed("Treasure", "Battlefield").map((o) => o.id);
      // The untargeted Treasure is left: Abrade's target was already gone.
      expect(still).toEqual([treasures[0]]);
    } finally {
      await closeTable(t);
    }
  });
});

const TREASURE = "0060ce13-67e2-5607-a29b-721c743e6770";
