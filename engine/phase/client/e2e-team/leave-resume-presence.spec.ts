import { test, expect } from "@playwright/test";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume, LR-03/LR-04), protocol only (E2E_NO_WEB=1).
 *
 * The server told a seat that the other seat left or came back only as an
 * event at that moment (OpponentDisconnected / OpponentReconnected), to the
 * sockets connected then. A seat that was itself away at that moment was
 * never told, so its table showed the wrong thing until the next change.
 *
 * The rule now: right after a rejoin's GameStarted the server sends
 * OpponentDisconnected for every seat that is away. A rejoin followed by none
 * means everyone is at the table, and the table clears its notice on every
 * rejoin (leave-resume-away-notice.spec.ts checks what the player sees).
 */

type Json = Record<string, unknown>;
const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

const frames = (seat: ProtocolSeat): Json[] => (seat as unknown as { queue: Json[] }).queue;

async function table(): Promise<{ ana: ProtocolSeat; ben: ProtocolSeat }> {
  const code = nextCode();
  const ana = await ProtocolSeat.connect(server.url, "Ana");
  await ana.host(deck, { code, sandbox: true });
  const ben = await ProtocolSeat.connect(server.url, "Ben");
  await ben.join(code, deck);
  await ana.until("the game", () => ana.state !== null);
  return { ana, ben };
}

/**
 * Whether what `seat` received from frame `from` on says the other seat is
 * away: an OpponentDisconnected after its bootstrap, or a bootstrap that
 * names who is away (whatever a fix calls the field).
 */
function toldOpponentIsAway(seat: ProtocolSeat, from: number): boolean {
  const got = frames(seat).slice(from);
  if (got.some((m) => m.type === "OpponentDisconnected")) return true;
  const bootstrap = got.find((m) => m.type === "GameStarted")?.data as Json | undefined;
  return bootstrap !== undefined && Object.keys(bootstrap).some((key) => /disconnect|away|absent|presence|connected/i.test(key));
}

test("a seat that comes back while the other seat is away is told so", async () => {
  const { ana, ben } = await table();
  try {
    const before = frames(ana).length;
    ben.close();
    await ana.until("Ben leaving", () => frames(ana).slice(before).some((m) => m.type === "OpponentDisconnected"));

    // Ana's own connection blips (or she closes the tab and returns): Ben is still away.
    const rejoin = frames(ana).length;
    await ana.reconnect();
    await ana.until("word that Ben is away", () => toldOpponentIsAway(ana, rejoin), 3_000).catch(() => undefined);
    expect(toldOpponentIsAway(ana, rejoin), `Ana's rejoin got only: ${frames(ana).slice(rejoin).map((m) => m.type).filter((x) => x !== "Pong").join(", ")}`).toBe(true);
  } finally {
    ana.close();
    ben.close();
  }
});

test("a seat that was away when the other seat came back is not told she is away when it rejoins", async () => {
  const { ana, ben } = await table();
  try {
    const before = frames(ben).length;
    // Ana leaves; Ben is told.
    ana.close();
    await ben.until("Ana leaving", () => frames(ben).slice(before).some((m) => m.type === "OpponentDisconnected"));
    // Ben's connection drops; Ana comes back meanwhile; then Ben's returns.
    ben.close();
    (ana as unknown as { closedBy: string | null }).closedBy = null;
    await ana.reconnect();
    (ben as unknown as { closedBy: string | null }).closedBy = null;
    const rejoin = frames(ben).length;
    // ProtocolSeat.reconnect needs the joiner's token and code, which only a host seat records.
    const token = frames(ben).map((m) => (m.data as Json | undefined)?.player_token).find((x) => typeof x === "string" && x !== "") as string;
    ben.code = ana.code;
    ben.token = token;
    await ben.reconnect();
    // Ana is at the table: nothing after Ben's rejoin says she is away.
    await ben.until("settle", () => false, 1_500).catch(() => undefined);
    const after = frames(ben).slice(rejoin).map((m) => String(m.type));
    expect(after, "Ben's rejoin was answered").toContain("GameStarted");
    expect(after.filter((type) => type === "OpponentDisconnected"), `after his rejoin Ben was told: ${after.filter((x) => x !== "Pong").join(", ")}`).toEqual([]);
  } finally {
    ana.close();
    ben.close();
  }
});
