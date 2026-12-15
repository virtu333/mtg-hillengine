import { create } from "zustand";

import type { GameState } from "../adapter/types.ts";

/**
 * mtg-hillengine fork: "stop at my next priority", the table's hold-priority
 * control. Under fixed stops the engine recommends passing over the player's
 * own spell or trigger, and the client sends that pass at once. A player who
 * wants to answer their own object (Ephemerate in response to Solitude's evoke
 * sacrifice trigger) arms a hold first; the next window that would be passed
 * for them is kept until they act. Holding is the player's choice, like holding
 * priority on MTGO, so it never depends on what they could cast.
 */
interface PriorityHoldState {
  /** Waiting for the next window that would be passed automatically. */
  armed: boolean;
  /** The window being held: it stays held while the stack and step are unchanged. */
  held: string | null;
  arm: () => void;
  cancel: () => void;
}

export const usePriorityHold = create<PriorityHoldState>((set) => ({
  armed: false,
  held: null,
  arm: () => set({ armed: true }),
  cancel: () => set({ armed: false, held: null }),
}));

/** The window's identity: same step, same stack. */
export function priorityWindowIdentity(state: GameState, generation: number | string | undefined): string {
  return JSON.stringify([generation ?? null, state.turn_number, state.phase, state.stack.map((entry) => entry.id)]);
}

/**
 * Whether the automatic pass for this window is held. The first window met
 * while armed takes the hold; that window stays held until it changes.
 */
export function holdsPriorityWindow(window: string): boolean {
  const { armed, held } = usePriorityHold.getState();
  if (held === window) return true;
  if (!armed) return false;
  usePriorityHold.setState({ armed: false, held: window });
  return true;
}

export function togglePriorityHold(): void {
  const { armed, cancel, arm } = usePriorityHold.getState();
  if (armed) cancel();
  else arm();
}
