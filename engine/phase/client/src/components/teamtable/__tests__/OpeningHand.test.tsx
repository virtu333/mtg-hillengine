import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { MulliganNotes } from "../MulliganNotes.tsx";
import { OpeningPrompt } from "../OpeningPrompt.tsx";
import { forgetMulliganNotes } from "../mulliganNote.ts";
import { forgetOpeningCaptures, MAX_SEND_TRIES, SEND_TIMEOUT_MS, type OpeningCapture, type OpeningView, stepCapture } from "../openingHand.ts";

vi.mock("../../../game/dispatch.ts", () => ({ dispatchAction: () => Promise.resolve() }));
vi.mock("../GameNotes.tsx", async (orig) => ({
  ...(await orig<typeof import("../GameNotes.tsx")>()),
  gameNotesKey: () => "ABCD-3",
}));
// Card art is not what these tests look at.
vi.mock("../read/NameCard.tsx", () => ({ NameCard: ({ name }: { name: string }) => <span>{name}</span> }));

const POOL = ["Island", "Mountain", "Opt", "Swiftspear", "Lightning Strike", "Play with Fire", "Negate"];

/** A small seeded generator, so a failure prints a seed that reproduces it. */
function rng(seed: number) {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 2 ** 32;
  };
}

describe("reading the opening hand", () => {
  it("records every seven and the bottom cards for any London sequence, however the screen re-renders", () => {
    for (let seed = 1; seed <= 300; seed++) {
      const r = rng(seed);
      const pick = <T,>(xs: T[]) => xs[Math.floor(r() * xs.length)];
      const mulligans = Math.floor(r() * 5);
      const sevens = Array.from({ length: mulligans + 1 }, () => Array.from({ length: 7 }, () => pick(POOL)));
      const kept = sevens[mulligans];
      const order = [...kept.keys()].sort(() => r() - 0.5);
      const bottom = order.slice(0, mulligans).map((i) => kept[i]);
      const after = kept.filter((_, i) => !order.slice(0, mulligans).includes(i));

      // A reload partway through the mulligans starts watching late.
      const start = r() < 0.2 ? Math.floor(r() * (mulligans + 1)) : 0;
      const views: OpeningView[] = [];
      for (let m = start; m <= mulligans; m++) {
        const renders = 1 + Math.floor(r() * 3);
        for (let k = 0; k < renders; k++) views.push({ kind: "decide", mulligans: m, hand: sevens[m], free: false });
        if (r() < 0.3) views.push({ kind: "wait" });
      }
      if (mulligans > 0) views.push({ kind: "decide", mulligans, hand: kept, free: false }); // choosing the bottom cards
      views.push({ kind: "after", hand: after, fresh: true }, { kind: "after", hand: after, fresh: false });

      let c: OpeningCapture | undefined;
      for (const v of views) c = stepCapture(c, 1, v);
      expect(c, `seed ${seed}`).toMatchObject({ game: 1, from: start, seen: sevens.slice(start) });
      expect([...(c?.bottom ?? [])].sort(), `seed ${seed}`).toEqual([...bottom].sort());
      expect(c?.lost, `seed ${seed}`).toBeUndefined();
    }
  });

  it("sends nothing when the hand on the table no longer matches the kept seven", () => {
    let c = stepCapture(undefined, 1, { kind: "decide", mulligans: 0, hand: POOL, free: false });
    c = stepCapture(c, 1, { kind: "after", hand: ["Island", "Island"], fresh: true });
    expect(c?.lost).toBe(true);
    expect(c?.bottom).toBeNull();
    // A kept seven with no mulligan can't have lost a card to the bottom (first seen after a reload, mid-game).
    let d = stepCapture(undefined, 1, { kind: "decide", mulligans: 0, hand: POOL, free: false });
    d = stepCapture(d, 1, { kind: "after", hand: POOL.slice(1), fresh: true });
    expect(d?.lost).toBe(true);
  });

  it("sends nothing when the bottom count isn't what the mulligans owe, or the page reloaded after play began", () => {
    const sevenB = ["Swiftspear", "Swiftspear", "Opt", "Island", "Mountain", "Mountain", "Negate"];
    const muld = () => {
      const c = stepCapture(undefined, 1, { kind: "decide", mulligans: 0, hand: POOL, free: false });
      return stepCapture(c, 1, { kind: "decide", mulligans: 1, hand: sevenB, free: false });
    };
    // Kept six but the hand shows seven less two (a land played and a card drawn since).
    expect(stepCapture(muld(), 1, { kind: "after", hand: sevenB.slice(2), fresh: true })?.lost).toBe(true);
    // Or still holds all seven, with one owed.
    expect(stepCapture(muld(), 1, { kind: "after", hand: sevenB, fresh: true })?.lost).toBe(true);
    // Reloaded mid-game: the hand is the kept seven less a played Island, which looks like a bottom.
    const later = stepCapture(muld(), 1, { kind: "after", hand: sevenB.filter((n) => n !== "Island"), fresh: false });
    expect(later?.lost).toBe(true);
    expect(later?.bottom).toBeNull();
  });

  it("owes one card fewer after a free first mulligan", () => {
    let c = stepCapture(undefined, 1, { kind: "decide", mulligans: 0, hand: POOL, free: true });
    c = stepCapture(c, 1, { kind: "decide", mulligans: 1, hand: [...POOL].reverse(), free: true });
    expect(stepCapture(c, 1, { kind: "after", hand: [...POOL].reverse(), fresh: true })?.bottom).toEqual([]);
  });

  it("replaces a seven redrawn at the same count (Serum Powder) instead of counting it as a mulligan", () => {
    const powdered = ["Negate", "Negate", "Opt", "Opt", "Island", "Island", "Mountain"];
    let c = stepCapture(undefined, 1, { kind: "decide", mulligans: 0, hand: POOL, free: false });
    c = stepCapture(c, 1, { kind: "decide", mulligans: 1, hand: POOL.slice().reverse(), free: false });
    c = stepCapture(c, 1, { kind: "decide", mulligans: 1, hand: powdered, free: false });
    expect(c?.seen).toEqual([POOL, powdered]);
  });

  it("starts over for the next game and ignores the screens before the first decision", () => {
    expect(stepCapture(undefined, 1, { kind: "after", hand: POOL, fresh: true })).toBeUndefined();
    let c = stepCapture(undefined, 1, { kind: "decide", mulligans: 0, hand: POOL, free: false });
    c = stepCapture(c, 1, { kind: "after", hand: POOL, fresh: true });
    expect(c?.bottom).toEqual([]);
    expect(stepCapture(c, 2, { kind: "after", hand: POOL, fresh: true })).toBeUndefined();
    const g2 = stepCapture(c, 2, { kind: "decide", mulligans: 0, hand: [...POOL].reverse(), free: false });
    expect(g2).toMatchObject({ game: 2, seen: [[...POOL].reverse()], bottom: null });
  });
});

function card(id: number, name: string): GameObject {
  return buildGameObject({ id, card_id: id, zone: "Hand", name, timestamp: id });
}

function table(hand: [number, string][], waitingFor: WaitingFor, game = 1) {
  const objects = Object.fromEntries(hand.map(([id, name]) => [id, card(id, name)]));
  const state = buildGameState({
    players: [buildPlayer({ id: 0, hand: hand.map(([id]) => id) }), buildPlayer({ id: 1 })],
    objects,
    waiting_for: waitingFor,
    game_number: game,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

const decide = (mulligans: number, phase: "Declare" | "BottomCards" = "Declare"): WaitingFor => ({
  type: "MulliganDecision",
  data: {
    pending: [
      { player: 0, mulligan_count: mulligans, phase: phase === "Declare" ? { type: "Declare" } : { type: "BottomCards", count: mulligans, then: { type: "Keep" } } },
      { player: 1, mulligan_count: 0, phase: { type: "Declare" } },
    ],
    free_first_mulligan: false,
  },
});
const opponentStillDeciding: WaitingFor = {
  type: "MulliganDecision",
  data: { pending: [{ player: 1, mulligan_count: 0, phase: { type: "Declare" } }], free_first_mulligan: false },
};

const first: [number, string][] = [[1, "Island"], [2, "Island"], [3, "Island"], [4, "Island"], [5, "Island"], [6, "Mountain"], [7, "Mountain"]];
const second: [number, string][] = [[11, "Swiftspear"], [12, "Swiftspear"], [13, "Opt"], [14, "Island"], [15, "Mountain"], [16, "Mountain"], [17, "Negate"]];

describe("opening hands on the team table", () => {
  const answer = (url: string, _init?: RequestInit) => Promise.resolve(new Response(url.includes("?key=") ? "[]" : "{}", { status: 200 }));
  const fetchMock = vi.fn(answer);
  beforeEach(() => {
    sessionStorage.clear();
    forgetOpeningCaptures();
    forgetMulliganNotes();
    fetchMock.mockClear();
    fetchMock.mockImplementation(answer);
    vi.stubGlobal("fetch", fetchMock);
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(() => {
    cleanup();
    forgetMulliganNotes();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  const puts = () =>
    fetchMock.mock.calls.filter(([url, init]) => url === "/api/auth/opening-hands" && init?.method === "PUT").map(([, init]) => JSON.parse(String(init?.body)));
  const props = { opponent: 1, opponentName: "Ana", hold: false };

  it("sends the player's own sevens and bottom card once the hand is kept, and only once", async () => {
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    table(second, decide(1));
    rerender(<OpeningPrompt {...props} />);
    table(second, decide(1, "BottomCards"));
    rerender(<OpeningPrompt {...props} />);
    expect(puts()).toEqual([]);
    // Negate went to the bottom; Ana is still deciding.
    table(second.filter(([id]) => id !== 17), opponentStillDeciding);
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    table(second.filter(([id]) => id !== 17), { type: "Priority", data: { player: 0 } } as WaitingFor);
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    expect(puts()).toEqual([
      { key: "ABCD-3", game: 1, mulligans: 0, seen: [first.map(([, n]) => n), second.map(([, n]) => n)], bottom: ["Negate"] },
    ]);
  });

  it("waits for the server to give this player a seat before reading a hand", async () => {
    useMultiplayerStore.setState({ activePlayerId: null });
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    table(first, { type: "Priority", data: { player: 0 } } as WaitingFor);
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    expect(puts()).toEqual([]);
  });

  it("sends nothing after a reload once play has started", async () => {
    sessionStorage.setItem("tt-opening:ABCD-3", JSON.stringify({ 1: { game: 1, from: 0, seen: [second.map(([, n]) => n)], bottom: null } }));
    table(second.filter(([id]) => id !== 14), { type: "Priority", data: { player: 0 } } as WaitingFor);
    await act(async () => {
      render(<OpeningPrompt {...props} />);
    });
    expect(puts()).toEqual([]);
  });

  it("does not try again after the workspace refuses the hand", async () => {
    fetchMock.mockImplementation(() => Promise.resolve(new Response("{}", { status: 400 })));
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    for (let turn = 0; turn < 3; turn++) {
      table(first, { type: "Priority", data: { player: turn % 2 } } as WaitingFor);
      await act(async () => {
        rerender(<OpeningPrompt {...props} />);
      });
    }
    expect(puts()).toHaveLength(1);
  });

  it("still sends the hand when session storage is off", async () => {
    const full = () => {
      throw new DOMException("quota", "QuotaExceededError");
    };
    vi.stubGlobal("sessionStorage", { getItem: () => null, setItem: full, removeItem: () => {}, clear: () => {} });
    try {
      table(first, decide(0));
      const { rerender } = render(<OpeningPrompt {...props} />);
      table(first, opponentStillDeciding);
      await act(async () => {
        rerender(<OpeningPrompt {...props} />);
      });
      expect(puts()).toEqual([{ key: "ABCD-3", game: 1, mulligans: 0, seen: [first.map(([, n]) => n)], bottom: [] }]);
    } finally {
      vi.unstubAllGlobals();
      vi.stubGlobal("fetch", fetchMock);
    }
  });

  // Outside review 2026-12-15: storage that fills up mid-mulligan kept answering with its
  // older copy, so the second seven vanished and the kept hand was sent on every update.
  it("keeps the newest capture and sends it once when session storage fills up partway", async () => {
    const stored = new Map<string, string>();
    let writes = 0;
    vi.stubGlobal("sessionStorage", {
      getItem: (k: string) => stored.get(k) ?? null,
      setItem: (k: string, v: string) => {
        writes += 1;
        if (writes > 1) throw new DOMException("quota", "QuotaExceededError");
        stored.set(k, v);
      },
      removeItem: (k: string) => void stored.delete(k),
      clear: () => stored.clear(),
    });
    try {
      table(first, decide(0));
      const { rerender } = render(<OpeningPrompt {...props} />);
      table(second, decide(1));
      rerender(<OpeningPrompt {...props} />);
      table(second, decide(1, "BottomCards"));
      rerender(<OpeningPrompt {...props} />);
      for (let turn = 0; turn < 6; turn++) {
        table(second.filter(([id]) => id !== 17), { type: "Priority", data: { player: turn % 2 } } as WaitingFor);
        await act(async () => {
          rerender(<OpeningPrompt {...props} />);
        });
      }
      expect(puts()).toEqual([
        { key: "ABCD-3", game: 1, mulligans: 0, seen: [first.map(([, n]) => n), second.map(([, n]) => n)], bottom: ["Negate"] },
      ]);
      // The stale one-seven copy is gone, so a reload can't bring it back as current.
      expect(stored.size).toBe(0);
    } finally {
      vi.unstubAllGlobals();
      vi.stubGlobal("fetch", fetchMock);
    }
  });

  // Outside review 2026-12-17: a lapsed sign-in (401) marked the hand sent, so it was never filed.
  it("tries again after a lapsed sign-in and files the hand once the workspace takes it", async () => {
    let calls = 0;
    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      if (init?.method === "PUT") {
        calls += 1;
        return Promise.resolve(new Response("{}", { status: calls === 1 ? 401 : 200 }));
      }
      return answer(url, init);
    });
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    for (let turn = 0; turn < 4; turn++) {
      table(first, { type: "Priority", data: { player: turn % 2 } } as WaitingFor);
      await act(async () => {
        rerender(<OpeningPrompt {...props} />);
      });
    }
    expect(puts()).toHaveLength(2);
  });

  it("tries again after server failures, a bounded number of times", async () => {
    fetchMock.mockImplementation(() => Promise.resolve(new Response("{}", { status: 502 })));
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    for (let turn = 0; turn < MAX_SEND_TRIES + 3; turn++) {
      table(first, { type: "Priority", data: { player: turn % 2 } } as WaitingFor);
      await act(async () => {
        rerender(<OpeningPrompt {...props} />);
      });
    }
    expect(puts()).toHaveLength(MAX_SEND_TRIES);
  });

  for (const end of [{ type: "GameOver", data: { winner: 0 } }] as WaitingFor[]) {
    it(`files no hand when the opponent concedes before this player decides (${end.type})`, async () => {
      // Outside review 2026-12-16: the hand on screen was filed as "Kept 7".
      table(first, decide(0));
      const { rerender } = render(<OpeningPrompt {...props} />);
      table(first, end);
      await act(async () => {
        rerender(<OpeningPrompt {...props} />);
      });
      expect(puts()).toEqual([]);
    });
  }

  it("sends game 2's hand while game 1's send hangs, and tries game 1 again once it times out", async () => {
    // Outside review 2026-12-16: one send at a time for the whole match, with no time limit.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      if (init?.method === "PUT" && JSON.parse(String(init.body)).game === 1 && puts().length === 1) {
        return new Promise<Response>((_, reject) => init.signal?.addEventListener("abort", () => reject(new Error("aborted"))));
      }
      return answer(url, init);
    });
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    table(first, { type: "Priority", data: { player: 0 } } as WaitingFor);
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    expect(puts().map((p) => p.game)).toEqual([1]);
    table(second, decide(0), 2);
    rerender(<OpeningPrompt {...props} />);
    table(second, { type: "Priority", data: { player: 1 } } as WaitingFor, 2);
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    expect(puts().map((p) => p.game)).toEqual([1, 2]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SEND_TIMEOUT_MS);
    });
    table(second, { type: "Priority", data: { player: 0 } } as WaitingFor, 2);
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    expect(puts().map((p) => p.game)).toEqual([1, 2, 1]);
  });

  it("sends nothing outside team games", async () => {
    table(first, decide(0));
    useGameStore.setState({ gameMode: "ai" });
    const { rerender } = render(<OpeningPrompt {...props} />);
    table(first, { type: "Priority", data: { player: 0 } } as WaitingFor);
    useGameStore.setState({ gameMode: "ai" });
    await act(async () => {
      rerender(<OpeningPrompt {...props} />);
    });
    expect(puts()).toEqual([]);
    expect(screen.queryByText("Add mulligan notes")).toBeNull();
  });

  it("takes a mulligan note at the decision", async () => {
    vi.useFakeTimers();
    table(first, decide(0));
    render(<OpeningPrompt {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Add mulligan notes" }));
    // The box takes typing once the saved note is read.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByRole("textbox", { name: "Mulligan notes" })).not.toHaveAttribute("readonly");
    fireEvent.change(screen.getByRole("textbox", { name: "Mulligan notes" }), { target: { value: "No spells, ship it." } });
    await act(async () => {
      vi.advanceTimersByTime(1000);
    });
    expect(puts()).toEqual([{ key: "ABCD-3", game: 1, note: "No spells, ship it.", noteBase: [""] }]);
  });
});

describe("mulligan notes after a game", () => {
  const row = { game: 2, mulligans: 0, seen: [first.map(([, n]) => n), second.map(([, n]) => n)], bottom: ["Negate"], note: "", later: false, dismissed: false, filed: false };
  let server: typeof row;
  const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
    if (init?.method === "PUT") server = { ...server, ...JSON.parse(String(init.body)) };
    return new Response(JSON.stringify(url.includes("?key=") ? [server] : server), { status: 200 });
  });
  beforeEach(() => {
    forgetMulliganNotes();
    server = { ...row };
    fetchMock.mockClear();
    vi.stubGlobal("fetch", fetchMock);
  });
  afterEach(() => {
    cleanup();
    forgetMulliganNotes();
    vi.unstubAllGlobals();
  });
  const sent = () => fetchMock.mock.calls.filter(([, i]) => i?.method === "PUT").map(([, i]) => JSON.parse(String(i?.body)));

  it("shows the kept hand and offers notes, Later and Dismiss", async () => {
    render(<MulliganNotes matchKey="ABCD-3" game={2} />);
    expect(await screen.findByText(/Kept 6 after a mulligan/)).toBeInTheDocument();
    expect(screen.getByTitle("Negate (bottom)")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    expect(await screen.findByText("On the deck's Hands tab for later")).toBeInTheDocument();
    expect(sent()).toEqual([{ key: "ABCD-3", game: 2, later: true }]);
  });

  it("goes away for this game on Dismiss", async () => {
    const { container } = render(<MulliganNotes matchKey="ABCD-3" game={2} />);
    fireEvent.click(await screen.findByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(container).toBeEmptyDOMElement());
    expect(sent()).toEqual([{ key: "ABCD-3", game: 2, dismissed: true }]);
  });

  it("sits under the game notes, each saving to its own place", async () => {
    const notesCalls: { url: string; init?: RequestInit }[] = [];
    fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
      if (url.startsWith("/api/auth/game-notes")) {
        notesCalls.push({ url, init });
        return new Response(init?.method === "PUT" ? "{}" : "[]", { status: 200 });
      }
      if (init?.method === "PUT") server = { ...server, ...JSON.parse(String(init.body)) };
      return new Response(JSON.stringify(url.includes("?key=") ? [server] : server), { status: 200 });
    });
    // Loaded here: importing GameNotes first would bind openingHand to the real gameNotesKey
    // (the three modules import each other) before the mock above takes its place.
    const { GameNotes } = await import("../GameNotes.tsx");
    render(<GameNotes matchKey="ABCD-3" game={2} lost={false} />);
    const section = await screen.findByRole("group", { name: "Opening hand" });
    expect(section).toHaveTextContent(/Kept 6 after a mulligan/);
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    expect(await screen.findByText("On the deck's Hands tab for later")).toBeInTheDocument();
    expect(sent()).toEqual([{ key: "ABCD-3", game: 2, later: true }]);
    // The game notes read their own endpoint and sent nothing for the hand.
    expect(notesCalls.some(({ init }) => init?.method === "PUT")).toBe(false);
    expect(notesCalls.length).toBeGreaterThan(0);
  });

  it("opens with the note written at the mulligan", async () => {
    server = { ...row, note: "Ship the Islands." };
    render(<MulliganNotes matchKey="ABCD-3" game={2} />);
    expect(await screen.findByDisplayValue("Ship the Islands.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Later" })).toBeNull();
  });
});

// Outside review 2026-12-16: a save could leave while an older one was still out; the workspace
// could apply them in either order, so an older note could win while the box said Saved.
describe("mulligan note saves", () => {
  type Pending = { body: Record<string, unknown>; keepalive: boolean; answer: (status?: number) => void };
  let puts: Pending[];
  let server: Record<string, unknown>;
  let reads: number;
  let readFails: number;
  /** Reads held until the test lets them go (each answers with the server as it is then). */
  let held: (() => void)[] | null;
  beforeEach(() => {
    held = null;
    vi.useFakeTimers();
    forgetMulliganNotes();
    useMultiplayerStore.setState({ activePlayerId: 0 });
    puts = [];
    reads = 0;
    readFails = 0;
    server = { game: 1, mulligans: 0, seen: [], bottom: [], note: "", later: false, dismissed: false, filed: false };
    vi.stubGlobal(
      "fetch",
      vi.fn((url: string, init?: RequestInit) => {
        // Card art on the prompt asks for image data: not what these tests look at.
        if (!url.startsWith("/api/auth/opening-hands")) return Promise.resolve(new Response("{}", { status: 404 }));
        if (init?.method !== "PUT") {
          reads += 1;
          if (reads <= readFails) return Promise.resolve(new Response("{}", { status: 502 }));
          if (held) {
            // The read is served now; its answer arrives when the test lets it go.
            const rows = JSON.stringify([server]);
            return new Promise<Response>((resolve) => held!.push(() => resolve(new Response(rows, { status: 200 }))));
          }
          return Promise.resolve(new Response(JSON.stringify([server]), { status: 200 }));
        }
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        return new Promise<Response>((resolve) => {
          puts.push({
            body,
            keepalive: !!init.keepalive,
            answer: (status = 200) => {
              // The workspace applies a save when it answers it, in whatever order that is,
              // unless the note was written from a note it no longer holds.
              const { noteBase, ...fields } = body;
              if (status === 200 && fields.note !== undefined && noteBase !== undefined) {
                const bases = (Array.isArray(noteBase) ? noteBase : [noteBase]).map((b) => String(b).trim());
                if (!bases.includes(String(server.note))) {
                  resolve(new Response(JSON.stringify({ error: "changed", hand: server }), { status: 409 }));
                  return;
                }
              }
              if (typeof fields.note === "string") fields.note = fields.note.trim();
              if (status === 200) server = { ...server, ...fields };
              resolve(new Response(JSON.stringify(server), { status }));
            },
          });
        });
      }),
    );
  });
  afterEach(() => {
    cleanup();
    forgetMulliganNotes();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });
  const box = () => screen.getByRole("textbox", { name: "Mulligan notes" });
  const settle = (ms = 0) =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });
  const type = async (text: string) => {
    fireEvent.change(box(), { target: { value: text } });
    await settle(1000);
  };
  const open = async () => {
    table(first, decide(0));
    render(<OpeningPrompt opponent={1} opponentName="Ana" hold={false} />);
    fireEvent.click(screen.getByRole("button", { name: "Add mulligan notes" }));
    await settle();
  };

  it("sends one save at a time, so an older note can't land after a newer one", async () => {
    await open();
    await type("one");
    expect(puts.map((p) => p.body.note)).toEqual(["one"]);
    await type("one two");
    // "one" is still out: "one two" waits for its answer.
    expect(puts).toHaveLength(1);
    expect(screen.queryByText("Saved to the workshop")).toBeNull();
    puts[0].answer();
    await settle();
    expect(puts.map((p) => p.body.note)).toEqual(["one", "one two"]);
    expect(screen.queryByText("Saved to the workshop")).toBeNull();
    puts[1].answer();
    await settle();
    expect(server.note).toBe("one two");
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  it("sends only the field that changed: Later alone, then the note alone", async () => {
    server = { ...server, seen: [first.map(([, n]) => n)] };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    await settle();
    expect(puts.map((p) => p.body)).toEqual([{ key: "ABCD-3", game: 1, later: true }]);
    puts[0].answer();
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Add notes now" }));
    await type("Should have kept.");
    expect(puts.map((p) => p.body).at(-1)).toEqual({ key: "ABCD-3", game: 1, note: "Should have kept.", noteBase: [""] });
  });

  it("keeps what is typed before the saved note is read, after the saved note", async () => {
    // The box takes focus as it opens: a player who types at once loses nothing to the read.
    held = [];
    server = { ...server, note: "Saved earlier." };
    await open();
    expect(box()).not.toHaveAttribute("readonly");
    fireEvent.change(box(), { target: { value: "Seven Islands." } });
    expect(box()).toHaveValue("Seven Islands.");
    held.splice(0).forEach((go) => go());
    await settle(1000);
    expect(box()).toHaveValue("Saved earlier.\n\nSeven Islands.");
    expect(puts.map((p) => p.body)).toEqual([
      { key: "ABCD-3", game: 1, note: "Saved earlier.\n\nSeven Islands.", noteBase: ["Saved earlier."] },
    ]);
    puts[0].answer();
    await settle();
    expect(server.note).toBe("Saved earlier.\n\nSeven Islands.");
  });

  it("a save of its own that landed before the first read is not taken as a note from somewhere else", async () => {
    readFails = 1;
    await open();
    await type("abc");
    puts[0].answer();
    await settle(1600);
    // Still typing when the read is tried again (3 s after the first): it finds the note this
    // page saved, before this typing's save goes.
    fireEvent.change(box(), { target: { value: "abcd" } });
    await settle(500);
    expect(reads).toBe(2);
    expect(puts).toHaveLength(1);
    expect(box()).toHaveValue("abcd");
    await settle(1000);
    expect(puts.map((p) => p.body.note)).toEqual(["abc", "abcd"]);
    puts[1].answer();
    await settle();
    expect(server.note).toBe("abcd");
  });

  it("when the read fails, a save of what was typed keeps the saved note too, and the read is tried again", async () => {
    readFails = 1;
    server = { ...server, note: "Saved earlier." };
    await open();
    await type("typed early");
    // Written from no note: the workspace holds one, so it answers with it and both are kept.
    expect(puts.map((p) => p.body)).toEqual([{ key: "ABCD-3", game: 1, note: "typed early", noteBase: [""] }]);
    puts[0].answer();
    await settle();
    expect(box()).toHaveValue("Saved earlier.\n\ntyped early");
    puts[1].answer();
    await settle(3000);
    expect(reads).toBe(2);
    expect(server.note).toBe("Saved earlier.\n\ntyped early");
    expect(box()).toHaveValue("Saved earlier.\n\ntyped early");
  });

  it("says a failed save failed, and tries it again", async () => {
    await open();
    await type("ship it");
    puts[0].answer(502);
    await settle();
    expect(screen.getByText("Couldn't save. Trying again.")).toBeInTheDocument();
    await settle(3000);
    expect(puts.map((p) => p.body.note)).toEqual(["ship it", "ship it"]);
    puts[1].answer();
    await settle();
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  it("on page hide with a save out, sends the latest at once and again once both are answered", async () => {
    await open();
    await type("one");
    fireEvent.change(box(), { target: { value: "one two" } });
    window.dispatchEvent(new Event("pagehide"));
    await settle();
    expect(puts.map((p) => [p.body.note, p.keepalive])).toEqual([
      ["one", false],
      ["one two", true],
    ]);
    // The workspace answers the copy first: the older save is still out, so nothing goes yet.
    puts[1].answer();
    await settle();
    expect(puts).toHaveLength(2);
    // Then the older save, which overwrites the copy: the latest goes again.
    puts[0].answer();
    await settle();
    expect(puts.map((p) => p.body.note)).toEqual(["one", "one two", "one two"]);
    puts[2].answer();
    await settle();
    expect(server.note).toBe("one two");
    // The older save was refused as written from an older note, but nothing was changed elsewhere.
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  // Fresh review 2026-12-16: a save that never answered held up every later save, at "Saving…".
  it("gives up on a save that never answers and tries again", async () => {
    await open();
    await type("one");
    await type("one two");
    expect(puts).toHaveLength(1);
    await settle(10000);
    expect(screen.getByText("Couldn't save. Trying again.")).toBeInTheDocument();
    await settle(3000);
    expect(puts.map((p) => p.body.note)).toEqual(["one", "one two"]);
    puts[1].answer();
    await settle();
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  // Fresh review 2026-12-16: a read served before Later was saved answered after it and
  // brought the Later and Dismiss buttons back.
  it("keeps Later shown when an older read answers after the save", async () => {
    server = { ...server, seen: [first.map(([, n]) => n)] };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    await settle();
    cleanup();
    held = [];
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    puts[0].answer();
    await settle();
    expect(screen.getByText("On the deck's Hands tab for later")).toBeInTheDocument();
    held.forEach((go) => go());
    await settle();
    expect(screen.getByText("On the deck's Hands tab for later")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Later" })).toBeNull();
  });

  // Fresh review 2026-12-16: a reopened box must not drop typing or lose it to an older read.
  // The box reopens on each mulligan screen: for a game this page already read, it takes
  // typing at once, and a read asked before the newest save can't replace what was typed.
  it("a reopened box takes typing at once and keeps it over an older read", async () => {
    server = { ...server, seen: [first.map(([, n]) => n)], note: "abc" };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    await type("abcd");
    cleanup();
    held = [];
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(box()).toHaveValue("abcd");
    expect(box()).not.toHaveAttribute("readonly");
    await type("abcdef");
    held.forEach((go) => go());
    await settle();
    expect(box()).toHaveValue("abcdef");
    // The first box sent a copy as it closed; once both are answered the newest text goes.
    puts[0].answer();
    puts[1].answer();
    await settle();
    expect(puts.map((p) => p.body.note)).toEqual(["abcd", "abcd", "abcdef"]);
    puts[2].answer();
    await settle();
    expect(server.note).toBe("abcdef");
  });

  // Outside review 2026-12-17: a box reopened from this page's cached note took typing before
  // the read, and its save replaced a newer note written in another tab.
  it("keeps both texts when the note was changed in another tab, and says so", async () => {
    server = { ...server, seen: [first.map(([, n]) => n)], note: "First" };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(box()).toHaveValue("First");
    cleanup();
    // Another tab adds to the note.
    server = { ...server, note: "First + second tab edits" };
    held = [];
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(box()).toHaveValue("First");
    await type("First + my edit");
    expect(puts[0].body).toMatchObject({ note: "First + my edit", noteBase: ["First"] });
    puts[0].answer();
    await settle();
    expect(server.note).toBe("First + second tab edits");
    expect(box()).toHaveValue("First + second tab edits + my edit");
    expect(puts[1].body).toMatchObject({ note: "First + second tab edits + my edit", noteBase: ["First + second tab edits"] });
    puts[1].answer();
    await settle();
    expect(server.note).toBe("First + second tab edits + my edit");
    expect(screen.getByText("Changed somewhere else too. Both texts kept and saved.")).toBeInTheDocument();
    // The read held from before: it can't take the text back.
    held.forEach((go) => go());
    await settle();
    expect(box()).toHaveValue("First + second tab edits + my edit");
    expect(puts).toHaveLength(2);
  });

  // Outside review 2026-12-19: a box reopened after this page had read a newer note from
  // another tab showed this page's older saved text, paired with the newer note as its base,
  // so typing on it replaced the other tab's note with no conflict.
  it("a reopened box shows the newer note this page read, not its own older save", async () => {
    server = { ...server, seen: [first.map(([, n]) => n)], note: "Keep" };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    await type("Keep against control");
    puts[0].answer();
    await settle();
    expect(server.note).toBe("Keep against control");
    cleanup();
    // Another tab changes it, and this page reads the change.
    server = { ...server, note: "Mull against control" };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(box()).toHaveValue("Mull against control");
    cleanup();
    // The box opens again; its read is slow, and the player types at once.
    held = [];
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(box()).toHaveValue("Mull against control");
    await type("Mull against control unless on the draw");
    puts.at(-1)!.answer();
    await settle();
    held.forEach((go) => go());
    await settle();
    expect(server.note).toBe("Mull against control unless on the draw");
    expect(box()).toHaveValue("Mull against control unless on the draw");
  });

  // Fresh review of that fix: a newer note learned from a Later save's answer (no read) must
  // also be what typing is written from, or the merge repeats the other tab's words.
  it("a reopened box that shows a note learned from a Later save writes from it", async () => {
    server = { ...server, seen: [first.map(([, n]) => n)], note: "Keep" };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    await type("");
    puts[0].answer();
    await settle();
    expect(server.note).toBe("");
    // Another tab writes a note; this page learns it only from its Later save's answer.
    server = { ...server, note: "Keep vs control" };
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    await settle();
    puts[1].answer();
    await settle();
    cleanup();
    held = [];
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(box()).toHaveValue("Keep vs control");
    await type("Keep vs control, mull vs aggro");
    puts.at(-1)!.answer();
    await settle();
    held.forEach((go) => go());
    await settle();
    expect(server.note).toBe("Keep vs control, mull vs aggro");
  });

  it("keeps both texts when they don't share a start, and writes the next typing from the merged note", async () => {
    server = { ...server, note: "Keep on the draw" };
    await open();
    expect(box()).toHaveValue("Keep on the draw");
    server = { ...server, note: "Mull it" };
    await type("Keep on the draw, maybe");
    puts[0].answer();
    await settle();
    expect(box()).toHaveValue("Mull it\n\nKeep on the draw, maybe");
    puts[1].answer();
    await settle();
    await type("Mull it\n\nKeep on the draw, maybe. Kept.");
    expect(puts[2].body.noteBase).toEqual(["Mull it\n\nKeep on the draw, maybe"]);
    puts[2].answer();
    await settle();
    expect(server.note).toBe("Mull it\n\nKeep on the draw, maybe. Kept.");
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  it("a copy sent on page hide beside a save still out lands whichever is answered first", async () => {
    await open();
    await type("one");
    fireEvent.change(box(), { target: { value: "one two" } });
    window.dispatchEvent(new Event("pagehide"));
    await settle();
    // The page is gone: the older save lands first, then the copy, which is written from either.
    puts[0].answer();
    puts[1].answer();
    await settle(0);
    expect(server.note).toBe("one two");
  });

  // Fresh review of the fix: a copy sent on page hide that landed made this page's next save
  // look like a conflict with its own text ("Keep, mull; mull").
  it("a landed page-hide copy is this page's own text: typing on from it is no conflict", async () => {
    await open();
    await type("Keep");
    fireEvent.change(box(), { target: { value: "Keep, mull" } });
    window.dispatchEvent(new Event("pagehide"));
    await settle();
    puts[0].answer();
    await settle();
    await type("Keep; mull");
    puts[1].answer();
    await settle();
    expect(puts[2].body.note).toBe("Keep; mull");
    puts[2].answer();
    await settle();
    expect(server.note).toBe("Keep; mull");
    expect(box()).toHaveValue("Keep; mull");
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  it("an older save refused because this page's own copy landed first is no conflict", async () => {
    await open();
    await type("a");
    fireEvent.change(box(), { target: { value: "ab" } });
    window.dispatchEvent(new Event("pagehide"));
    await settle();
    fireEvent.change(box(), { target: { value: "abc" } });
    await settle(1000);
    puts[1].answer();
    await settle();
    puts[0].answer();
    await settle();
    expect(box()).toHaveValue("abc");
    expect(puts[2].body.note).toBe("abc");
    puts[2].answer();
    await settle();
    expect(server.note).toBe("abc");
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  it("keeps saving through any number of conflicts in a row, and after them", async () => {
    await open();
    await type("mine");
    for (let i = 0; i < 5; i++) {
      server = { ...server, note: `other ${i}` };
      puts.at(-1)!.answer();
      await settle();
    }
    puts.at(-1)!.answer();
    await settle();
    // Each other version was kept in turn, this page's text last.
    expect(String(server.note).startsWith("other 4\n\nother 3")).toBe(true);
    expect(String(server.note).endsWith("other 0\n\nmine")).toBe(true);
    expect(screen.getByText("Changed somewhere else too. Both texts kept and saved.")).toBeInTheDocument();
    await type(`${server.note} again`);
    puts.at(-1)!.answer();
    await settle();
    expect(String(server.note).endsWith("mine again")).toBe(true);
    expect(screen.getByText("Saved to the workshop")).toBeInTheDocument();
  });

  it("never drops either text: a saved note that holds this page's words, or one cleared elsewhere", async () => {
    await open();
    server = { ...server, note: "Should mulligan" };
    await type("mull");
    puts[0].answer();
    await settle();
    expect(box()).toHaveValue("Should mulligan\n\nmull");
    puts[1].answer();
    await settle();
    expect(server.note).toBe("Should mulligan\n\nmull");
    // Cleared on the Hands tab while this page adds to it: this page's text stays, and says so.
    server = { ...server, note: "" };
    await type("Should mulligan\n\nmull, more");
    puts[2].answer();
    await settle();
    puts[3].answer();
    await settle();
    expect(server.note).toBe("Should mulligan\n\nmull, more");
    expect(screen.getByText("Changed somewhere else too. Both texts kept and saved.")).toBeInTheDocument();
  });

  it("holds both texts when together they are over the limit, until the note is shortened", async () => {
    server = { ...server, note: "x".repeat(1500) };
    await open();
    server = { ...server, note: "y".repeat(1500) };
    await type(`${"x".repeat(1500)} z`);
    puts[0].answer();
    await settle(5000);
    expect(puts).toHaveLength(1);
    expect(box()).toHaveValue(`${"y".repeat(1500)}\n\n${"x".repeat(1500)} z`);
    expect(screen.getByText(/over 2,000 characters/)).toBeInTheDocument();
    await type("y and x, short");
    expect(puts[1].body).toMatchObject({ note: "y and x, short", noteBase: ["y".repeat(1500)] });
    puts[1].answer();
    await settle();
    expect(server.note).toBe("y and x, short");
  });

  it("names at most five notes as written from, however many copies go while a save hangs", async () => {
    await open();
    await type("a");
    for (const text of ["ab", "abc", "abcd", "abcde", "abcdef", "abcdefg", "abcdefgh"]) {
      fireEvent.change(box(), { target: { value: text } });
      window.dispatchEvent(new Event("pagehide"));
      await settle();
    }
    expect(puts.length).toBe(8);
    for (const p of puts) expect((p.body.noteBase as string[]).length).toBeLessThanOrEqual(5);
    // The newest copies name the newest notes sent.
    expect(puts.at(-1)!.body.noteBase).toEqual(["", "abcdefg", "abcdef", "abcde", "abcd"]);
  });

  // Dave 2026-12-17: notes while mulliganing, on every screen of it, and every seven kept for later.
  it("keeps the note box open and its text through every mulligan screen", async () => {
    const props = { opponent: 1, opponentName: "Ana", hold: false };
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Add mulligan notes" }));
    await settle();
    await type("Two lands, no plays.");
    const screens: [string, () => void][] = [
      ["the next seven", () => table(second, decide(1))],
      ["the bottom cards", () => table(second, decide(1, "BottomCards"))],
      ["the wait for the opponent", () => table(second.filter(([id]) => id !== 17), opponentStillDeciding)],
    ];
    // The same box all the way: its text, and the focus of a player typing in it, survive
    // screens the opponent's choices change (the wait gives way with no click of theirs).
    box().focus();
    const theBox = box();
    for (const [, show] of screens) {
      show();
      rerender(<OpeningPrompt {...props} />);
      await settle();
      expect(box()).toBe(theBox);
      expect(document.activeElement).toBe(theBox);
      expect(box()).toHaveValue("Two lands, no plays.");
      expect(box()).not.toHaveAttribute("readonly");
    }
    await type("Two lands, no plays. Six was fine.");
    puts.forEach((p) => p.answer());
    await settle();
    puts.forEach((p) => p.answer());
    await settle();
    expect(server.note).toBe("Two lands, no plays. Six was fine.");
    expect(screen.queryByRole("button", { name: "Add mulligan notes" })).toBeNull();
  });

  it("starts each game's openings with the box closed", async () => {
    await open();
    await type("Game one note.");
    cleanup();
    table(first, decide(0), 2);
    render(<OpeningPrompt opponent={1} opponentName="Ana" hold={false} />);
    await settle();
    expect(screen.getByRole("button", { name: "Add mulligan notes" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Mulligan notes" })).toBeNull();
  });

  it("shows each seven thrown back above the kept hand after the game", async () => {
    server = { ...server, seen: [first.map(([, n]) => n), second.map(([, n]) => n)], bottom: ["Negate"] };
    render(<MulliganNotes matchKey="ABCD-3" game={1} />);
    await settle();
    expect(screen.getByRole("group", { name: "Opening hand" })).toHaveTextContent("Kept 6 after a mulligan");
    const thrown = screen.getByLabelText("Mulligan 1");
    expect(thrown).toHaveTextContent("Mulliganed");
    for (const [, n] of first) expect(thrown).toHaveTextContent(n);
    expect(screen.getByLabelText("Kept hand")).toHaveTextContent("Swiftspear");
    expect(screen.getByTitle("Negate (bottom)")).toBeInTheDocument();
  });

  // Fresh review 2026-12-17: the opponent's keep ended the opening mid-word, the box went away
  // and the rest of the typing reached the table's shortcuts (Space passes priority).
  it("keeps the box while the player types after the opening ends, until they leave it", async () => {
    const props = { opponent: 1, opponentName: "Ana", hold: false };
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Add mulligan notes" }));
    await settle();
    table(first, opponentStillDeciding);
    rerender(<OpeningPrompt {...props} />);
    await settle();
    box().focus();
    fireEvent.focus(box());
    fireEvent.change(box(), { target: { value: "Kept, Ana is" } });
    // Ana keeps: play begins.
    table(first, { type: "Priority", data: { player: 0 } } as WaitingFor);
    rerender(<OpeningPrompt {...props} />);
    await settle();
    expect(document.activeElement).toBe(box());
    fireEvent.change(box(), { target: { value: "Kept, Ana is still choosing." } });
    // Leaving the box ends it; what was typed goes.
    fireEvent.blur(box());
    await settle(1000);
    expect(screen.queryByRole("textbox", { name: "Mulligan notes" })).toBeNull();
    expect(puts.map((p) => p.body.note).at(-1)).toBe("Kept, Ana is still choosing.");
  });

  it("does not keep a box nobody is typing in once the opening ends", async () => {
    const props = { opponent: 1, opponentName: "Ana", hold: false };
    table(first, decide(0));
    const { rerender } = render(<OpeningPrompt {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Add mulligan notes" }));
    await settle();
    fireEvent.blur(box());
    table(first, { type: "Priority", data: { player: 0 } } as WaitingFor);
    rerender(<OpeningPrompt {...props} />);
    await settle();
    expect(screen.queryByRole("textbox", { name: "Mulligan notes" })).toBeNull();
  });
});
