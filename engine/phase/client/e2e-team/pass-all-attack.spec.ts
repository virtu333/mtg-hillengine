import { test } from "@playwright/test";

import { browserPassesUntil, closeTable, create, expect, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (races, RC-04). "Pass all" (a held Space, shown as
 * "Passing until Ana acts") ends when something of Ana's is on the stack. An
 * attack puts nothing on the stack, and the held pass used to pass Ben's
 * window after Ana declared attackers too: the one window before blocks,
 * which the table's default stops (declare attackers, every turn) exist to
 * give him. An attack now ends the run; a run begun with the attack already
 * declared passes that window as before.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** Past the table's settle wait for a new window (a press sooner is ignored on purpose). */
const SETTLE = 900;

/** Ana's first main phase with a Bear that can attack, Ana holding priority, Ben waiting. */
async function anaWithAnAttacker(t: Table): Promise<number> {
  const { host, guest } = t;
  const [bear] = await create(t, "Grizzly Bears", host.player, "Battlefield");
  await host.debug({ type: "SetSummoningSickness", data: { object_id: bear, sick: false } });
  await setPhase(t, "PreCombatMain", host.player);
  await host.until("Ana's priority", () => host.mine());
  await expect(guest.page.getByRole("button", { name: "Waiting for Ana" })).toBeVisible();
  await guest.page.waitForTimeout(SETTLE);
  return bear;
}

/** Ana attacks with the Bear and passes: the window after attackers is Ben's. */
async function anaAttacksAndPasses(t: Table, bear: number): Promise<void> {
  const { host } = t;
  const prompt = host.state!.waiting_for;
  expect(prompt.type).toBe("DeclareAttackers");
  const target = (prompt.data as { valid_attack_targets: unknown[] }).valid_attack_targets[0];
  await host.play({ type: "DeclareAttackers", data: { attacks: [[bear, target]], bands: [] } });
  await host.until("Ana's priority after attacking", () => host.mine() && host.state!.waiting_for.type === "Priority");
  expect(host.state!.phase).toBe("DeclareAttackers");
  await host.play({ type: "PassPriority" });
  await host.until("Ben to be asked", () => host.waitingSeat() === t.me);
}

const where = (t: Table) => `${t.host.state!.phase}:${t.host.state!.waiting_for.type}`;

test("control: without a held pass, Ben has the window after Ana's attackers are declared", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const bear = await anaWithAnAttacker(t);
    await browserPassesUntil(t, "Ana's attack prompt", () => host.mine() && host.state!.waiting_for.type === "DeclareAttackers");
    await anaAttacksAndPasses(t, bear);
    await guest.page.waitForTimeout(2_000);
    expect(where(t)).toBe("DeclareAttackers:Priority");
    expect(host.waitingSeat()).toBe(t.me);
  } finally {
    await closeTable(t);
  }
});

test("Pass all ends when Ana attacks: Ben has the window after her attackers are declared", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    const bear = await anaWithAnAttacker(t);
    // Ben, waiting on Ana in her main phase, sets up "pass all".
    await page.keyboard.down(" ");
    await page.waitForTimeout(800);
    await page.keyboard.up(" ");
    const pill = page.getByRole("button", { name: /Passing until Ana acts/ });
    await expect(pill).toBeVisible();

    // Ana goes to combat; Ben's held pass passes his quiet windows on the way.
    for (let i = 0; i < 6 && host.state!.waiting_for.type !== "DeclareAttackers"; i++) {
      await host.until("Ana's turn to act", () => host.mine(), 10_000);
      if (host.state!.waiting_for.type === "Priority") {
        const revision = host.revision;
        await host.play({ type: "PassPriority" });
        await host.until("the game to move", () => host.revision > revision && host.mine(), 10_000);
      }
    }
    await anaAttacksAndPasses(t, bear);
    await page.waitForTimeout(2_000);

    // Ana acted: the held pass is over and Ben is asked, with the attack in front of him.
    expect(where(t), "Ben's held pass passed the window after Ana's attack").toBe("DeclareAttackers:Priority");
    expect(host.waitingSeat()).toBe(t.me);
    await expect(pill).toHaveCount(0);
  } finally {
    await closeTable(t);
  }
});

test("a held pass begun after Ana's attack passes that window: Ben has seen the attack", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    const bear = await anaWithAnAttacker(t);
    await browserPassesUntil(t, "Ana's attack prompt", () => host.mine() && host.state!.waiting_for.type === "DeclareAttackers");
    await anaAttacksAndPasses(t, bear);
    expect(where(t)).toBe("DeclareAttackers:Priority");
    await page.waitForTimeout(SETTLE);
    await page.keyboard.down(" ");
    await page.waitForTimeout(800);
    await page.keyboard.up(" ");
    // The run passes the window it began in and ends at the blocks, which it never answers.
    await host.until("Ben's blocks", () => host.state!.waiting_for.type === "DeclareBlockers", 10_000);
    expect(host.waitingSeat()).toBe(t.me);
  } finally {
    await closeTable(t);
  }
});
