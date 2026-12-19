import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { GameObject, GameState, ObjectId } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import type { PatchOp, ReplayResponse, ReplayStep, ReplayViewName } from "../replay/replayData.ts";
import { TeamReplayPage } from "../replay/TeamReplayPage.tsx";

/**
 * The replay viewer as a teammate uses it: open a recorded match, step
 * through it with the keys and the log, switch views. The workspace and game
 * server are faked with the payload the game server sends (patched boards).
 */

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: vi.fn(() => Promise.resolve()),
}));

function card(id: ObjectId, name: string, owner: number, zone: GameObject["zone"], visible = true): GameObject {
  return buildGameObject({ id, card_id: id, name, zone, owner, controller: owner, display_visible_to_viewer: visible });
}

/** Seat 0 is Sam, seat 1 is Ana. A seat's view names only its own hand; the both-hands view names both. */
function board(opts: { view: ReplayViewName; samLife?: number; anaLife?: number; turn?: number; active?: 0 | 1; game?: number }): GameState {
  const sam = opts.view !== "1";
  const ana = opts.view !== "0";
  const objects: Record<string, GameObject> = {
    1: card(1, sam ? "Shock" : "Hidden card", 0, "Hand", sam),
    2: card(2, sam ? "Island" : "Hidden card", 0, "Hand", sam),
    3: card(3, ana ? "Llanowar Elves" : "Hidden card", 1, "Hand", ana),
    4: card(4, ana ? "Forest" : "Hidden card", 1, "Hand", ana),
  };
  return buildGameState({
    players: [
      buildPlayer({ id: 0, life: opts.samLife ?? 20, hand: [1, 2] }),
      buildPlayer({ id: 1, life: opts.anaLife ?? 20, hand: [3, 4] }),
    ],
    objects,
    turn_number: opts.turn ?? 1,
    active_player: opts.active ?? 0,
    game_number: opts.game ?? 1,
    phase: "PreCombatMain",
  });
}

const step = (s: Partial<ReplayStep> & Pick<ReplayStep, "label" | "turn">): ReplayStep => ({ kind: "act", game: 1, verified: true, active: 0, ...s });

/**
 * Game 1: Sam casts Shock at Ana, Ana passes (nothing happens), Shock resolves,
 * Ana's turn 2, one decision replay could not reproduce, then the game goes on.
 * Game 2 starts on Ana's turn.
 */
function replay(view: ReplayViewName, access: "team" | "players" = "team"): ReplayResponse {
  const steps: ReplayStep[] = [
    step({ kind: "start", label: "Game 1 begins", turn: 1 }),
    step({ ordinal: 0, line: 3, actor: 0, label: "P1 casts Shock targeting P2", turn: 1, ms: 4200 }),
    step({ ordinal: 1, line: 4, actor: 1, label: "P2 pass priority", quiet: true, turn: 1 }),
    step({ ordinal: 2, line: 5, actor: 0, label: "Shock deals 2 damage to P2", turn: 1 }),
    step({ ordinal: 3, line: 6, actor: 1, label: "P2 plays Forest", turn: 2, active: 1 }),
    step({ ordinal: 4, line: 7, actor: 1, label: "P2 attacks", turn: 2, active: 1, verified: false }),
    step({ kind: "start", label: "The game goes on from here", turn: 2, active: 1 }),
    step({ kind: "start", game: 2, label: "Game 2 begins", turn: 1, active: 1 }),
  ];
  const first = board({ view });
  const frames: Array<PatchOp[] | null> = [
    [[[], first]],
    [[["players", 0, "hand"], [2]]],
    [],
    [[["players", 1, "life"], 18]],
    [[["turn_number"], 2], [["active_player"], 1]],
    null,
    [[["players", 1, "life"], 17]],
    [[[], board({ view, game: 2, active: 1 })]],
  ];
  return {
    meta: {
      recordId: "ABCD-1-ff",
      matchId: "m1",
      sessionId: "s1",
      players: ["Sam", "Ana"],
      games: [{ number: 1, winner: "a" }, { number: 2, winner: null }],
      view,
      access,
    },
    replay: { v: 1, build: "abc", seat: view === "1" ? 1 : 0, hands: view === "both" ? "both" : "seat", steps, frames },
  };
}

function fakeWorkspace() {
  const asked: string[] = [];
  const fetchImpl = vi.fn(async (url: string) => {
    const view = new URL(url, "https://game.test").searchParams.get("view") as ReplayViewName;
    asked.push(view);
    return new Response(JSON.stringify(replay(view)), { status: 200 });
  }) as unknown as typeof fetch;
  return { fetchImpl, asked };
}

function open(query = "", fetchImpl: typeof fetch) {
  return render(
    <MemoryRouter initialEntries={[`/replay/team/ABCD-1-ff${query}`]}>
      <Routes>
        <Route path="/replay/team/:recordId" element={<TeamReplayPage fetchImpl={fetchImpl} />} />
      </Routes>
    </MemoryRouter>,
  );
}

const life = (seat: 0 | 1) => useGameStore.getState().gameState?.players[seat]?.life;
const current = () => screen.getByRole("button", { current: "step" }).textContent;
const press = (key: string, shiftKey = false) => act(() => {
  fireEvent.keyDown(window, { key, shiftKey });
});

afterEach(() => {
  cleanup();
});

describe("replay viewer", () => {
  it("steps through the game with names in the log, folding passes that changed nothing", async () => {
    const { fetchImpl } = fakeWorkspace();
    open("", fetchImpl);
    await screen.findByText("Game 1 begins");
    expect(current()).toContain("Game 1 begins");

    press("ArrowRight");
    expect(current()).toContain("Sam casts Shock targeting Ana");
    expect(current()).toContain("4s");
    expect(useGameStore.getState().gameState?.players[0]?.hand).toEqual([2]);

    // Ana's pass changed nothing: the next step is the damage.
    press("ArrowRight");
    expect(current()).toContain("Shock deals 2 damage to Ana");
    expect(life(1)).toBe(18);
    expect(screen.queryByText("Ana pass priority")).toBeNull();

    // Going back shows the earlier board as it was.
    press("ArrowLeft");
    expect(life(1)).toBe(20);
    expect(useGameStore.getState().gameMode).toBe("spectate");

    // Passes can be shown and stepped onto.
    fireEvent.click(screen.getByLabelText("Show passes"));
    press("ArrowRight");
    expect(current()).toContain("Ana pass priority");
  });

  it("keeps the last board where replay lost track, and says so", async () => {
    const { fetchImpl } = fakeWorkspace();
    open("", fetchImpl);
    await screen.findByText("Game 1 begins");
    fireEvent.click(screen.getByText("Ana attacks"));
    expect(screen.getByRole("status").textContent).toContain("lost track");
    expect(useGameStore.getState().gameState?.turn_number).toBe(2);
    expect(life(1)).toBe(18);
    press("ArrowRight");
    expect(screen.queryByRole("status")).toBeNull();
    expect(life(1)).toBe(17);
  });

  it("moves a turn at a time, jumps between games, and opens on a linked decision", async () => {
    const { fetchImpl } = fakeWorkspace();
    open("?at=2", fetchImpl);
    await screen.findByText("Game 1 begins");
    expect(current()).toContain("Shock deals 2 damage");

    press("ArrowRight", true);
    expect(current()).toContain("Ana plays Forest");
    press("ArrowLeft", true);
    expect(current()).toContain("Game 1 begins");

    fireEvent.click(within(screen.getByRole("group", { name: "Game" })).getByText(/Game 2/));
    expect(current()).toContain("Game 2 begins");
    expect(useGameStore.getState().gameState?.game_number).toBe(2);
    expect(within(screen.getByRole("group", { name: "Game" })).getByText(/Game 1 · Sam/)).toBeTruthy();
  });

  it("shows both hands face up when allowed, and one player's own view on request", async () => {
    const { fetchImpl, asked } = fakeWorkspace();
    const { container } = open("", fetchImpl);
    await screen.findByText("Game 1 begins");
    const far = screen.getByTestId("replay-far-hand");
    expect([...far.querySelectorAll("[data-known-card]")].map((n) => n.getAttribute("data-known-card"))).toEqual(["Llanowar Elves", "Forest"]);
    expect(screen.getByText("Teammates can see both hands")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Ana's view" }));
    await waitFor(() => expect(asked).toEqual(["both", "1"]));
    await waitFor(() => expect(screen.queryByTestId("replay-far-hand")).toBeNull());
    // Ana at the bottom now; Sam's hand is backs at the top.
    expect(container.querySelectorAll(".tt-back:not(.tt-known)").length).toBe(2);
    expect(screen.getByRole("button", { name: "Ana's view" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("settles when a view is picked and then the shown view picked again before it arrives", async () => {
    const { fetchImpl } = fakeWorkspace();
    let release: (() => void) | null = null;
    const slow = vi.fn(async (url: string) => {
      if (url.includes("view=1")) await new Promise<void>((r) => { release = r; });
      return fetchImpl(url);
    }) as unknown as typeof fetch;
    open("", slow);
    await screen.findByText("Game 1 begins");
    fireEvent.click(screen.getByRole("button", { name: "Ana's view" }));
    expect(await screen.findByText("Loading…")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Both hands" }));
    await waitFor(() => expect(screen.queryByText("Loading…")).toBeNull());
    await act(async () => release?.());
    expect(screen.getByRole("button", { name: "Both hands" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByTestId("replay-far-hand")).toBeTruthy();
  });

  it("opens a link to a pass on that pass, with passes shown", async () => {
    const { fetchImpl } = fakeWorkspace();
    open("?at=1", fetchImpl);
    await screen.findByText("Game 1 begins");
    expect(current()).toContain("Ana pass priority");
    expect((screen.getByLabelText("Show passes") as HTMLInputElement).checked).toBe(true);
    expect(useGameStore.getState().gameState?.players[0]?.hand).toEqual([2]);
  });

  it("keeps the step when the view changes, at the start of a game too", async () => {
    const { fetchImpl } = fakeWorkspace();
    open("", fetchImpl);
    await screen.findByText("Game 1 begins");
    fireEvent.click(within(screen.getByRole("group", { name: "Game" })).getByText(/Game 2/));
    expect(current()).toContain("Game 2 begins");
    fireEvent.click(screen.getByRole("button", { name: "Ana's view" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Ana's view" }).getAttribute("aria-pressed")).toBe("true"));
    expect(current()).toContain("Game 2 begins");
    expect(useGameStore.getState().gameState?.game_number).toBe(2);
  });

  it("keeps the decision when the view changes and the new view leaves steps out", async () => {
    // A player's own view has no step for the other player's cast they weren't shown live
    // (hidden casting): the steps differ between views, so the place is kept by decision.
    const fetchImpl = vi.fn(async (url: string) => {
      const view = new URL(url, "https://game.test").searchParams.get("view") as ReplayViewName;
      const full = replay(view);
      if (view === "1") {
        // Ana's view: no step for Sam's cast; its change arrives with the next step.
        const steps = full.replay.steps.filter((st) => st.ordinal !== 0);
        const frames = full.replay.frames.filter((_, i) => i !== 1);
        frames[1] = [...(full.replay.frames[1] ?? []), ...(full.replay.frames[2] ?? [])];
        full.replay = { ...full.replay, steps, frames };
      }
      return new Response(JSON.stringify(full), { status: 200 });
    }) as unknown as typeof fetch;
    open("", fetchImpl);
    await screen.findByText("Game 1 begins");
    fireEvent.click(screen.getByText("Shock deals 2 damage to Ana"));
    // Every board put on the table while the view changes is the kept step's
    // (turn 1, Ana at 18): never, for a render, the new view's board at the
    // old view's index.
    const shown: string[] = [];
    const stop = useGameStore.subscribe((st) => {
      const g = st.gameState;
      if (g) shown.push(`turn ${g.turn_number}, Ana ${g.players[1]?.life}`);
    });
    fireEvent.click(screen.getByRole("button", { name: "Ana's view" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Ana's view" }).getAttribute("aria-pressed")).toBe("true"));
    expect(current()).toContain("Shock deals 2 damage to Ana");
    expect(life(1)).toBe(18);
    // Back to both hands.
    fireEvent.click(screen.getByRole("button", { name: "Both hands" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Both hands" }).getAttribute("aria-pressed")).toBe("true"));
    expect(current()).toContain("Shock deals 2 damage to Ana");
    stop();
    expect(new Set(shown)).toEqual(new Set(["turn 1, Ana 18"]));
    // On Sam's cast: Ana's view has no such step, so it opens on the step before.
    fireEvent.click(screen.getByText("Sam casts Shock targeting Ana"));
    await waitFor(() => expect(current()).toContain("Sam casts Shock targeting Ana"));
    fireEvent.click(screen.getByRole("button", { name: "Ana's view" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Ana's view" }).getAttribute("aria-pressed")).toBe("true"));
    expect(current()).toContain("Game 1 begins");
  });

  it("stays on the view that is showing when another view fails to load", async () => {
    const { fetchImpl } = fakeWorkspace();
    const flaky = vi.fn(async (url: string) =>
      url.includes("view=1") ? new Response(JSON.stringify({ error: "The game server did not answer." }), { status: 502 }) : fetchImpl(url),
    ) as unknown as typeof fetch;
    open("", flaky);
    await screen.findByText("Game 1 begins");
    press("ArrowRight");
    fireEvent.click(screen.getByRole("button", { name: "Ana's view" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain("did not answer");
    expect(screen.getByRole("button", { name: "Both hands" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("button", { name: "Ana's view" }).getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByTestId("replay-far-hand")).toBeTruthy();
    expect(current()).toContain("Sam casts Shock");
  });

  it("says when only the two players can watch", async () => {
    const fetchImpl = vi.fn(async () => new Response(JSON.stringify(replay("both", "players")), { status: 200 })) as unknown as typeof fetch;
    open("", fetchImpl);
    await screen.findByText("Game 1 begins");
    expect(screen.getByText("Only the two players can watch")).toBeTruthy();
    expect(screen.queryByText("Teammates can see both hands")).toBeNull();
  });

  it("tells a teammate when the players kept the replay to themselves", async () => {
    const fetchImpl = vi.fn(async () => new Response(JSON.stringify({ error: "The players kept this replay to themselves." }), { status: 403 })) as unknown as typeof fetch;
    open("", fetchImpl);
    expect(await screen.findByText("The players kept this replay to themselves.")).toBeTruthy();
    expect(screen.queryByTestId("replay-far-hand")).toBeNull();
  });

  it("says why when the replay can't load", async () => {
    const fetchImpl = vi.fn(async () => new Response(JSON.stringify({ error: "This match has no recording." }), { status: 404 })) as unknown as typeof fetch;
    open("", fetchImpl);
    expect(await screen.findByText("This match has no recording.")).toBeTruthy();
  });
});
