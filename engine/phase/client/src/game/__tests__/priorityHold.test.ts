import { afterEach, describe, expect, it } from "vitest";

import type { GameState } from "../../adapter/types";
import { buildGameState, buildStackEntry } from "../../test/factories/gameStateFactory";
import {
  endPriorityHold,
  followPriorityHold,
  holdsPriorityWindow,
  isPriorityWindowHeld,
  togglePriorityHold,
  usePriorityHold,
} from "../priorityHold";

function at(phase: string, stack: number[], turn = 3, waiting?: GameState["waiting_for"]): GameState {
  return buildGameState({
    turn_number: turn,
    phase,
    stack: stack.map((id) => buildStackEntry({ id, controller: 0 })),
    ...(waiting ? { waiting_for: waiting } : {}),
  } as Partial<GameState>);
}

afterEach(() => usePriorityHold.getState().cancel());

describe("stop at my next priority", () => {
  it("does nothing until armed", () => {
    expect(holdsPriorityWindow(at("Upkeep", []))).toBe(false);
  });

  it("holds an empty-stack window only until something changes", () => {
    togglePriorityHold();
    expect(holdsPriorityWindow(at("Upkeep", []))).toBe(true);
    expect(isPriorityWindowHeld(at("Upkeep", []))).toBe(true);
    // The player cast something in the held window: still holding.
    expect(holdsPriorityWindow(at("Upkeep", [4]))).toBe(true);
    // It resolved and the stack is empty again: done.
    expect(holdsPriorityWindow(at("Upkeep", []))).toBe(false);
    expect(usePriorityHold.getState().active).toBeNull();
  });

  it("ends when the step changes", () => {
    togglePriorityHold();
    expect(holdsPriorityWindow(at("PreCombatMain", [5]))).toBe(true);
    expect(holdsPriorityWindow(at("BeginCombat", [9]))).toBe(false);
    expect(holdsPriorityWindow(at("BeginCombat", [9]))).toBe(false);
  });

  // The client asks about a hold only in windows it would pass by itself. The
  // stack can empty in a window the player stops in anyway (their own main
  // phase), and the hold must end there, not hold the next spell in the step.
  it("ends when the stack empties in a window the player stopped in anyway", () => {
    togglePriorityHold();
    expect(holdsPriorityWindow(at("PreCombatMain", [5]))).toBe(true);
    followPriorityHold(at("PreCombatMain", []));
    expect(holdsPriorityWindow(at("PreCombatMain", [7]))).toBe(false);
  });

  it("keeps holding while a resolved spell's triggers wait to be ordered", () => {
    // Evoked Solitude: held on the stack, resolves, then its two triggers wait
    // off the stack to be ordered before they go on it.
    togglePriorityHold();
    expect(holdsPriorityWindow(at("PreCombatMain", [5]))).toBe(true);
    const ordering = { type: "OrderTriggers", data: { player: 0, triggers: [] } } as unknown as GameState["waiting_for"];
    followPriorityHold(at("PreCombatMain", [], 3, ordering));
    expect(usePriorityHold.getState().active).not.toBeNull();
    // The triggers are on the stack: the window to Ephemerate is still held.
    followPriorityHold(at("PreCombatMain", [8, 9]));
    expect(holdsPriorityWindow(at("PreCombatMain", [8, 9]))).toBe(true);
  });

  it("counts a stack it only saw in windows it didn't hold", () => {
    togglePriorityHold();
    expect(holdsPriorityWindow(at("PreCombatMain", []))).toBe(true);
    // The player casts and resolves a spell without an automatic pass.
    followPriorityHold(at("PreCombatMain", [6]));
    followPriorityHold(at("PreCombatMain", []));
    expect(usePriorityHold.getState().active).toBeNull();
  });

  it("is replaced by passing the turn and toggled off by a second press", () => {
    togglePriorityHold();
    endPriorityHold();
    expect(holdsPriorityWindow(at("Upkeep", []))).toBe(false);
    togglePriorityHold();
    togglePriorityHold();
    expect(usePriorityHold.getState().armed).toBe(false);
  });
});
