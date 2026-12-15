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
 * A priority window: the game, turn and step, its prompt, and the stack.
 * Unrelated state updates that repeat the same prompt keep the same window;
 * two steps with the same prompt and an empty stack (main 1, then main 2) do not.
 */
export function priorityWindowKey(s: GameStoreState): string {
  const g = s.gameState;
  const stack = g?.stack ?? [];
  return [
    g?.game_number ?? "",
    g?.turn_number ?? "",
    g?.phase ?? "",
    JSON.stringify(s.waitingFor),
    stack.length,
    stack[stack.length - 1]?.id ?? "",
  ].join("|");
}

/** Whether this client may pass the window on screen now. */
export function mayPassNow(): boolean {
  const store = useGameStore.getState();
  return store.waitingFor?.type === "Priority" && getCanActForWaitingState() && !isPassWithheld(store);
}

/** What the main button draws while a press is held: its fill. */
export const usePassPress = create<{ since: number | null }>(() => ({ since: null }));

/** Where a press came from: Space, or a press on the main button. */
export type PressSource = "key" | "pointer";

interface Press {
  source: PressSource;
  window: string;
  /** The prompt object pressed on: any new prompt (every engine commit makes one) stops a hold. */
  prompt: unknown;
  shift: boolean;
  timer: ReturnType<typeof setTimeout>;
}

let press: Press | null = null;

function clear(): void {
  if (press) clearTimeout(press.timer);
  press = null;
  if (usePassPress.getState().since !== null) usePassPress.setState({ since: null });
}

/**
 * Starts a press on the window on screen. Does nothing unless this client may
 * pass it. A new press replaces any other, from either source.
 */
export function beginPassPress(shift: boolean, source: PressSource): void {
  clear();
  if (!mayPassNow()) return;
  const start = useGameStore.getState();
  const current: Press = {
    source,
    window: priorityWindowKey(start),
    prompt: start.waitingFor,
    shift,
    timer: setTimeout(() => {
      if (press !== current) return;
      const store = useGameStore.getState();
      // A key release the decision-input guard swallowed (the prompt changed
      // under the press) never reaches endPassPress: the changed prompt drops it here.
      const same = store.waitingFor === current.prompt && priorityWindowKey(store) === current.window;
      clear();
      if (!same || !mayPassNow() || !store.gameState) return;
      // The game loop passes this window, and every one after it the run covers.
      // The press is over: its release passes nothing more.
      usePassRun.getState().start(current.shift ? "always" : passRunKindFor(store.gameState), store.gameState);
    }, HOLD_MS),
  };
  press = current;
  usePassPress.setState({ since: performance.now() });
}

/**
 * Ends `source`'s press. "tap": let go before the hold, on the window it was
 * pressed in, which this client may still pass. "dropped": anything else (no
 * press of this source, the hold already started a run, the window moved on).
 */
export function endPassPress(source: PressSource): "tap" | "dropped" {
  const current = press;
  if (!current || current.source !== source) return "dropped";
  clear();
  if (priorityWindowKey(useGameStore.getState()) !== current.window || !mayPassNow()) return "dropped";
  return "tap";
}

/** Whether a press (of either source) is down and has not ended or become a held pass. */
export function isPassPressPending(): boolean {
  return press != null;
}

/** Drops a press without acting: focus lost, or (for `source`) the pointer left the button. */
export function cancelPassPress(source?: PressSource): void {
  if (!press || (source && press.source !== source)) return;
  clear();
}
