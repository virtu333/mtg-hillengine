import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { STUCK_AFTER_MS, StuckPrompt, watchedPrompt } from "../StuckPrompt.tsx";

const choose = { type: "NamedChoice", data: { player: 0, options: [] } } as unknown as WaitingFor;

function show(waitingFor: WaitingFor) {
  const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], waiting_for: waitingFor });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

describe("hang watchdog", () => {
  const fetchMock = vi.fn(() => Promise.resolve(new Response("{}")));
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("fetch", fetchMock);
    fetchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
    // jsdom lays nothing out: count any element as on screen.
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue({ width: 10, height: 10 } as DOMRect);
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("leaves board prompts and other players' prompts alone", () => {
    expect(watchedPrompt({ type: "Priority", data: { player: 0 } } as unknown as WaitingFor, true)).toBeNull();
    expect(watchedPrompt(choose, false)).toBeNull();
    expect(watchedPrompt(choose, true)).toBe("NamedChoice");
  });

  it("says so and reports once when nothing on screen answers the prompt", () => {
    show(choose);
    render(<StuckPrompt />);
    act(() => vi.advanceTimersByTime(STUCK_AFTER_MS - 1));
    expect(screen.queryByRole("status")).toBeNull();
    act(() => vi.advanceTimersByTime(1));
    expect(screen.getByRole("status").textContent).toContain("Switch to the basic table");
    act(() => vi.advanceTimersByTime(10_000));
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const body = JSON.parse((fetchMock.mock.calls[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body).toMatchObject({ prompt: "NamedChoice", table: "new" });
  });

  it("stays quiet while a dialog for the prompt is on screen", () => {
    show(choose);
    render(
      <>
        <div role="dialog">Choose a name</div>
        <StuckPrompt />
      </>,
    );
    act(() => vi.advanceTimersByTime(STUCK_AFTER_MS * 3));
    expect(screen.queryByRole("status")).toBeNull();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("counts a Phase panel beside the table but not the table's own buttons", () => {
    show(choose);
    const { rerender } = render(
      <>
        <div className="tt"><button type="button">Log</button></div>
        <div className="panel"><button type="button">Don't Pay</button></div>
        <StuckPrompt />
      </>,
    );
    act(() => vi.advanceTimersByTime(STUCK_AFTER_MS * 2));
    expect(screen.queryByRole("status")).toBeNull();
    rerender(
      <>
        <div className="tt"><button type="button">Log</button></div>
        <StuckPrompt />
      </>,
    );
    act(() => vi.advanceTimersByTime(STUCK_AFTER_MS * 3));
    expect(screen.getByRole("status").textContent).toContain("Switch to the basic table");
  });
});
