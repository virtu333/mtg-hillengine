import { create } from "zustand";

import { getCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { passRunKindFor, usePassRun } from "../../game/passRun.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { isPassWithheld } from "../../viewmodel/passAdmission.ts";

/**
 * mtg-hillengine fork: one press of the pass control on the team table, from
 * Space or a press on the main button. A tap passes once when it is let go; a
 * press held for HOLD_MS starts a held pass instead ("keep passing until they
 * act", or with Shift "pass the turn, even if they act").
 *
 * A press answers the window it was pressed in. If the game moves on before
 * the press is let go (or before the hold completes), the press is dropped.
 */
export const HOLD_MS = 500;

type GameStoreState = ReturnType<typeof useGameStore.getState>;

/**
 * A priority window: its prompt plus the stack. Unrelated state updates that
 * repeat the same prompt keep the same window.
 */
export function priorityWindowKey(s: GameStoreState): string {
  const stack = s.gameState?.stack ?? [];
  return `${JSON.stringify(s.waitingFor)}|${stack.length}|${stack[stack.length - 1]?.id ?? ""}`;
}

/** Whether this client may pass the window on screen now. */
export function mayPassNow(): boolean {
  const store = useGameStore.getState();
  return store.waitingFor?.type === "Priority" && getCanActForWaitingState() && !isPassWithheld(store);
}

/** What the main button draws while a press is held: its fill. */
export const usePassPress = create<{ since: number | null }>(() => ({ since: null }));

interface Press {
  window: string;
  shift: boolean;
  timer: ReturnType<typeof setTimeout>;
  held: boolean;
}

let press: Press | null = null;

function clear(): void {
  if (press) clearTimeout(press.timer);
  press = null;
  if (usePassPress.getState().since !== null) usePassPress.setState({ since: null });
}

/** Starts a press on the window on screen. Does nothing unless this client may pass it. */
export function beginPassPress(shift: boolean): void {
  clear();
  if (!mayPassNow()) return;
  const window = priorityWindowKey(useGameStore.getState());
  const current: Press = {
    window,
    shift,
    held: false,
    timer: setTimeout(() => {
      if (press !== current) return;
      const store = useGameStore.getState();
      if (priorityWindowKey(store) !== current.window || !mayPassNow() || !store.gameState) {
        clear();
        return;
      }
      current.held = true;
      usePassPress.setState({ since: null });
      // The game loop passes this window, and every one after it the run covers.
      usePassRun.getState().start(current.shift ? "always" : passRunKindFor(store.gameState), store.gameState);
    }, HOLD_MS),
  };
  press = current;
  usePassPress.setState({ since: performance.now() });
}

/**
 * Ends the press. "tap": let go before the hold, on the window it was pressed
 * in, which this client may still pass. "held": the hold already started a run.
 * "dropped": no press, or the window moved on.
 */
export function endPassPress(): "tap" | "held" | "dropped" {
  const current = press;
  clear();
  if (!current) return "dropped";
  if (current.held) return "held";
  if (priorityWindowKey(useGameStore.getState()) !== current.window || !mayPassNow()) return "dropped";
  return "tap";
}

/** Drops a press without acting (focus lost, pointer left the button). */
export function cancelPassPress(): void {
  clear();
}
