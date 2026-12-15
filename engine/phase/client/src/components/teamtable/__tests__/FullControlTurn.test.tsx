import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { useGameStore } from "../../../stores/gameStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { buildGameState } from "../../../test/factories/gameStateFactory.ts";
import { setFullControl, useFullControlPerTurn } from "../ActionCorner.tsx";

const mode = () => usePreferencesStore.getState().priorityPassingMode;
const atTurn = (gameId: string, turn: number) =>
  act(() => useGameStore.setState({ gameId, gameState: buildGameState({ turn_number: turn }) }));

describe("full control lasts one turn on the team table", () => {
  afterEach(() => {
    localStorage.clear();
    sessionStorage.clear();
    usePreferencesStore.getState().setPriorityPassingMode("Standard");
  });

  it("is off again when the next game opens, with the player's own mode back", () => {
    usePreferencesStore.getState().setPriorityPassingMode("SkipLowUseWindows");
    atTurn("g1", 7);
    const first = renderHook(() => useFullControlPerTurn());
    act(() => setFullControl(true));
    expect(mode()).toBe("FullControl");
    first.unmount();

    atTurn("g2", 1);
    renderHook(() => useFullControlPerTurn());
    expect(mode()).toBe("SkipLowUseWindows");
  });

  it("is off again in a new tab opened on a later turn", () => {
    usePreferencesStore.getState().setPriorityPassingMode("SkipLowUseWindows");
    atTurn("g1", 3);
    const first = renderHook(() => useFullControlPerTurn());
    act(() => setFullControl(true));
    first.unmount();
    sessionStorage.clear();

    atTurn("g1", 4);
    renderHook(() => useFullControlPerTurn());
    expect(mode()).toBe("SkipLowUseWindows");
  });

  it("stays on through a reload in the same turn", () => {
    atTurn("g1", 5);
    const first = renderHook(() => useFullControlPerTurn());
    act(() => setFullControl(true));
    first.unmount();
    act(() => useGameStore.setState({ gameState: null }));

    const again = renderHook(() => useFullControlPerTurn());
    atTurn("g1", 5);
    again.rerender();
    expect(mode()).toBe("FullControl");
    atTurn("g1", 6);
    expect(mode()).toBe("Standard");
  });
});
