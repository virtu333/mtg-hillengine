import { create } from "zustand";

import type { GameState } from "../adapter/types.ts";

/**
 * mtg-hillengine fork: "stop at my next priority", the table's hold-priority
 * control. Under fixed stops the engine recommends passing over the player's
 * own spell or trigger, and the client sends that pass at once. A player who
 * wants to answer their own object (Ephemerate in response to Solitude's evoke
 * sacrifice trigger) arms a hold first. Holding is the player's choice, like
 * holding priority on MTGO, so it never depends on what they could cast.
 *
 * Armed, the hold waits for the next window that would pass by itself. From
 * there it keeps every such window in the same step while the stack has
 * something on it (the spell, then the triggers it makes, then the answers),
 * and ends when the stack empties or the step changes. Armed on an empty stack
 * (to stop in a step with no stop), it keeps that window until something
 * changes. Passing the turn or resolving everything ends it.
 */
interface ActiveHold {
  turn: number;
  phase: string;
  /** The stack had something on it while held: an empty stack now ends the hold. */
  sawStack: boolean;
  /** The stack ids of the window that started an empty-stack hold. */
  started: string;
}

interface PriorityHoldState {
  /** Waiting for the next window that would be passed automatically. */
  armed: boolean;
  active: ActiveHold | null;
  arm: () => void;
  cancel: () => void;
}

export const usePriorityHold = create<PriorityHoldState>((set) => ({
  armed: false,
  active: null,
  arm: () => set({ armed: true }),
  cancel: () => set({ armed: false, active: null }),
}));

function stackIds(state: GameState): string {
  return state.stack.map((entry) => entry.id).join(",");
}

/** Where an active hold stands for `state`, without changing it. */
function activeCovers(active: ActiveHold, state: GameState): boolean {
  if (active.turn !== state.turn_number || active.phase !== state.phase) return false;
  if (state.stack.length > 0) return true;
  return !active.sawStack && active.started === stackIds(state);
}

/**
 * Whether the automatic pass for the window in `state` is held. Call only for
 * a window the client would otherwise pass. Updates the hold: an armed hold
 * starts here; an active one follows the stack, and ends when it no longer
 * covers the window.
 */
export function holdsPriorityWindow(state: GameState): boolean {
  const { armed, active } = usePriorityHold.getState();
  if (active) {
    if (activeCovers(active, state)) {
      if (state.stack.length > 0 && !active.sawStack) {
        usePriorityHold.setState({ active: { ...active, sawStack: true } });
      }
      return true;
    }
    usePriorityHold.setState({ active: null, armed: false });
    return false;
  }
  if (!armed) return false;
  usePriorityHold.setState({
    armed: false,
    active: {
      turn: state.turn_number,
      phase: state.phase,
      sawStack: state.stack.length > 0,
      started: stackIds(state),
    },
  });
  return true;
}

/**
 * Follows an active hold through every state, not only the windows that would
 * pass by themselves: a hold whose stack emptied in a window the player
 * stopped in anyway (their own main phase) ends there, rather than holding a
 * later, unrelated stack in the same step. Only a priority window counts as
 * the stack being done: mid-sequence it can be empty with more to come
 * (triggers waiting to be ordered after Solitude resolves, a choice made
 * while a spell resolves).
 */
export function followPriorityHold(state: GameState): void {
  const { active } = usePriorityHold.getState();
  if (!active) return;
  const sameStep = active.turn === state.turn_number && active.phase === state.phase;
  if (!sameStep || (state.waiting_for?.type === "Priority" && !activeCovers(active, state))) {
    usePriorityHold.setState({ active: null, armed: false });
  } else if (state.stack.length > 0 && !active.sawStack) {
    usePriorityHold.setState({ active: { ...active, sawStack: true } });
  }
}

/** Read-only: whether this window is being held for the player (for attention cues). */
export function isPriorityWindowHeld(state: GameState): boolean {
  const { active } = usePriorityHold.getState();
  return active != null && activeCovers(active, state);
}

export function togglePriorityHold(): void {
  const { armed, active, cancel, arm } = usePriorityHold.getState();
  if (armed || active) cancel();
  else arm();
}

/** A pass-the-turn or resolve-everything request replaces any hold. */
export function endPriorityHold(): void {
  const { armed, active, cancel } = usePriorityHold.getState();
  if (armed || active) cancel();
}
