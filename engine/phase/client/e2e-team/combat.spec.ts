import { type Page, test } from "@playwright/test";

import { browserPassesUntil, cardShowing, closeTable, create, expect, mainButton, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Plains"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** [blocker, attacker] pairs from the engine's combat state (blocker_to_attacker). */
function blocksOf(combat: unknown): Array<[number, number]> {
  const map = (combat as { blocker_to_attacker?: unknown } | undefined)?.blocker_to_attacker ?? {};
  const entries: Array<[unknown, unknown]> = Array.isArray(map) ? (map as Array<[unknown, unknown]>) : Object.entries(map as Record<string, unknown>);
  return entries.flatMap(([blocker, attackers]) => (attackers as number[]).map((a): [number, number] => [Number(blocker), Number(a)]));
}

/** Where a permanent is drawn once it has stopped moving. */
async function standing(page: Page, id: number): Promise<{ left: number; right: number; top: number; bottom: number; middle: number }> {
  const card = page.locator(`[data-side] [data-object-id="${id}"]`).first();
  let last = "";
  await expect.poll(async () => {
    const now = JSON.stringify(await card.boundingBox());
    const still = now === last;
    last = now;
    return still;
  }, { intervals: [150] }).toBe(true);
  const box = (await card.boundingBox())!;
  return { left: box.x, right: box.x + box.width, top: box.y, bottom: box.y + box.height, middle: box.x + box.width / 2 };
}

test.describe("blocking", () => {
  test("attackers and their blockers stand face to face, and step back when a block is taken back", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", host.player);
      const attackers = await create(t, "Grizzly Bears", host.player, "Battlefield", 3);
      for (const id of attackers) await host.debug({ type: "SetSummoningSickness", data: { object_id: id, sick: false } });
      const mine = await create(t, "Llanowar Elves", t.me, "Battlefield", 4);
      const home = await standing(page, mine[3]);
      await host.play({ type: "PassPriority" });
      await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
      const target = (host.state!.waiting_for.data as { valid_attack_targets: unknown[] }).valid_attack_targets[0];
      // The third Bears stays home.
      await host.play({ type: "DeclareAttackers", data: { attacks: attackers.slice(0, 2).map((id) => [id, target]), bands: [] } });
      await browserPassesUntil(t, "declare blockers", () => host.state?.waiting_for.type === "DeclareBlockers");
      const [left, right, stayed] = [await standing(page, attackers[0]), await standing(page, attackers[1]), await standing(page, attackers[2])];
      expect(left.top).toBeGreaterThan(stayed.top + 20);
      expect(right.top).toBe(left.top);

      const block = async (blocker: number, attacker: number) => {
        await cardShowing(page, blocker).click();
        await page.waitForTimeout(450);
        await cardShowing(page, attacker).click();
        await page.waitForTimeout(450);
      };
      // The two creatures furthest away gang up on the first attacker; clicks
      // on cards that have moved still mean the card under the pointer.
      await block(mine[3], attackers[0]);
      await block(mine[2], attackers[0]);
      await block(mine[0], attackers[1]);
      const [hit, b1, b2, other, single, bystander] = [
        await standing(page, attackers[0]), await standing(page, mine[2]), await standing(page, mine[3]),
        await standing(page, attackers[1]), await standing(page, mine[0]), await standing(page, mine[1]),
      ];
      expect((b1.middle + b2.middle) / 2).toBeCloseTo(hit.middle, 0);
      expect(single.middle).toBeCloseTo(other.middle, 0);
      for (const blocker of [b1, b2, single]) {
        expect(blocker.top).toBeGreaterThan(hit.bottom);
        expect(blocker.top - hit.bottom).toBeLessThan(20);
        expect(bystander.top).toBeGreaterThan(blocker.top + 20);
      }
      expect(Math.min(b1.right, b2.right)).toBeLessThanOrEqual(Math.max(b1.left, b2.left));

      // Clicking a blocker takes its block back, and it returns to its place.
      await cardShowing(page, mine[3]).click();
      await page.waitForTimeout(450);
      expect(await standing(page, mine[3])).toEqual(home);
      await mainButton(page, "Block").click();
      await host.until("blocks", () => host.state?.waiting_for.type !== "DeclareBlockers");
      expect(blocksOf(host.state!.combat).sort(([a], [b]) => a - b)).toEqual([[mine[0], attackers[1]], [mine[2], attackers[0]]]);
    } finally {
      await closeTable(t);
    }
  });

  test("one creature blocks one attacker", async ({ browser }) => {
    // Control for the case below: the ordinary block goes through the same clicks.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", host.player);
      const [attacker] = await create(t, "Grizzly Bears", host.player, "Battlefield");
      await host.debug({ type: "SetSummoningSickness", data: { object_id: attacker, sick: false } });
      const [guard] = await create(t, "Palace Guard", t.me, "Battlefield");
      await host.play({ type: "PassPriority" });
      await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
      const target = (host.state!.waiting_for.data as { valid_attack_targets: unknown[] }).valid_attack_targets[0];
      await host.play({ type: "DeclareAttackers", data: { attacks: [[attacker, target]], bands: [] } });
      await browserPassesUntil(t, "declare blockers", () => host.state?.waiting_for.type === "DeclareBlockers");
      await cardShowing(page, guard).click();
      await page.waitForTimeout(450);
      await cardShowing(page, attacker).click();
      await expect(mainButton(page, "Block")).toBeVisible();
      await page.waitForTimeout(450);
      await mainButton(page, "Block").click();
      await host.until("blocks", () => host.state?.waiting_for.type !== "DeclareBlockers");
      expect(blocksOf(host.state!.combat)).toEqual([[guard, attacker]]);
    } finally {
      await closeTable(t);
    }
  });

  test("a creature that can block two attackers blocks both", async ({ browser }) => {
    // Outside review 2026-12-15: selecting the blocker a second time cleared its
    // first block, and the declaration ended as No blocks.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", host.player);
      const attackers = await create(t, "Grizzly Bears", host.player, "Battlefield", 2);
      for (const id of attackers) await host.debug({ type: "SetSummoningSickness", data: { object_id: id, sick: false } });
      const [guard] = await create(t, "Palace Guard", t.me, "Battlefield");
      await host.play({ type: "PassPriority" });
      await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
      const target = (host.state!.waiting_for.data as { valid_attack_targets: unknown[] }).valid_attack_targets[0];
      await host.play({ type: "DeclareAttackers", data: { attacks: attackers.map((id) => [id, target]), bands: [] } });
      await browserPassesUntil(t, "declare blockers", () => host.state?.waiting_for.type === "DeclareBlockers");

      // Block the first Bears, then the second, with the same Palace Guard.
      for (const attacker of attackers) {
        await cardShowing(page, guard).click();
        await page.waitForTimeout(450);
        await cardShowing(page, attacker).click();
        await page.waitForTimeout(450);
      }
      // Two blocks are declared, so the main button offers to confirm them.
      await expect(mainButton(page, "Block")).toBeVisible();
      await page.waitForTimeout(450);
      await mainButton(page, "Block").click();
      await host.until("blocks", () => host.state?.waiting_for.type !== "DeclareBlockers");
      expect(blocksOf(host.state!.combat).filter(([b]) => b === guard).map(([, a]) => a).sort()).toEqual([...attackers].sort());
    } finally {
      await closeTable(t);
    }
  });
});

test.describe("attacking", () => {
  test("on a crowded board a second press on the same spot doesn't send the creature underneath", async ({ browser }) => {
    // Review of the small-card board: the picked attacker steps out of the row
    // and leaves its overlapped neighbour under the pointer.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      const elves = await create(t, "Llanowar Elves", t.me, "Battlefield", 14);
      for (const id of elves) await host.debug({ type: "SetSummoningSickness", data: { object_id: id, sick: false } });
      await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
      await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
      const [first, second] = [await standing(page, elves[4]), await standing(page, elves[5])];
      expect(second.left).toBeLessThan(first.right - 10);
      const spot = { x: (second.left + first.right) / 2, y: first.top + 45 };
      await page.mouse.move(spot.x, spot.y);
      await page.waitForTimeout(450);
      await page.mouse.down();
      await page.mouse.up();
      // A second press before the player could see what is there now.
      await page.waitForTimeout(120);
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(450);
      await expect(page.getByRole("button", { name: /^Attack with 1$/ })).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });

  /** The browser seat's two Grizzly Bears against the opponent's Ajani Goldmane, at declare attackers. */
  async function bearsAgainstAjani(t: Table): Promise<{ bears: number[]; ajani: number }> {
    const { host } = t;
    await setPhase(t, "PreCombatMain", t.me);
    const bears = await create(t, "Grizzly Bears", t.me, "Battlefield", 2);
    for (const id of bears) await host.debug({ type: "SetSummoningSickness", data: { object_id: id, sick: false } });
    // With its entry, so it gets its loyalty.
    const [ajani] = await create(t, "Ajani Goldmane", host.player, "Battlefield", 1, true);
    await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
    await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
    return { bears: [...bears].sort((a, b) => a - b), ajani };
  }

  /** Presses "Attack with 2" and returns [attacker, target] pairs from the engine's combat, by attacker. */
  async function confirmAttacks(t: Table): Promise<Array<[number, unknown]>> {
    const page = t.guest.page;
    const confirm = page.getByRole("button", { name: "Attack with 2" });
    await expect(confirm).toBeVisible();
    // The main button ignores clicks just after its prompt opens (BUTTON_SETTLE_MS, 400 ms).
    await page.waitForTimeout(450);
    await confirm.click();
    await t.host.until("attackers declared", () => t.host.state?.waiting_for.type !== "DeclareAttackers");
    const attackers = (t.host.state!.combat as { attackers: Array<{ object_id: number; attack_target: unknown }> }).attackers;
    return attackers.map((a): [number, unknown] => [a.object_id, a.attack_target]).sort(([a], [b]) => a - b);
  }

  test("Attack all with a planeswalker out asks where they go, and a click on it sends every attacker there", async ({ browser }) => {
    // Dave, 2026-12-15: an Attack all button that asks, as Arena does, when a
    // planeswalker or battle could be attacked.
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      const { bears, ajani } = await bearsAgainstAjani(t);
      await page.getByRole("button", { name: "Attack all" }).click();
      await expect(page.getByText("Choose what they attack").first()).toBeVisible();
      await cardShowing(page, ajani).click();
      await expect(page.getByText("Choose attackers").first()).toBeVisible();
      expect(await confirmAttacks(t)).toEqual(bears.map((id) => [id, { type: "Planeswalker", data: ajani }]));
    } finally {
      await closeTable(t);
    }
  });

  test("Esc leaves Attack all's question and they all attack the player", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      const { bears } = await bearsAgainstAjani(t);
      await page.getByRole("button", { name: "Attack all" }).click();
      await expect(page.getByText("Choose what they attack").first()).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.getByText("Choose attackers").first()).toBeVisible();
      expect(await confirmAttacks(t)).toEqual(bears.map((id) => [id, { type: "Player", data: t.host.player }]));
    } finally {
      await closeTable(t);
    }
  });
});
