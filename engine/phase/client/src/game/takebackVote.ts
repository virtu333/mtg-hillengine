import { create } from "zustand";

import type { GameState } from "../adapter/types";
import { priorityWindowKey } from "../components/teamtable/tableStore.ts";

/**
 * mtg-hillengine fork: what a takeback means for this table's automatic
 * passes. While a vote is open every action but a concession is refused, so
 * the table sends no automatic pass (a refused one would use up its tries and
 * leave the window to be passed by hand once the vote ends). And the window an
 * approved takeback restores waits for its player: it is the window the
 * player asked to have back, so the table does not pass it again by itself.
 */
interface TakebackVoteState {
  /** A takeback vote is open at this table. */
  open: boolean;
  /** The window an approved takeback restored, until the game leaves it. */
  heldWindow: string | null;
  /** The held window has been on screen (so leaving it ends the hold). */
  heldWindowShown: boolean;
}

export const useTakebackVote = create<TakebackVoteState>(() => ({
  open: false,
  heldWindow: null,
  heldWindowShown: false,
}));

/** The window a state shows: its prompt and where the game is. */
export function windowKeyOf(state: GameState | null | undefined): string | null {
  if (!state) return null;
  return `${JSON.stringify(state.waiting_for)}|${priorityWindowKey(state)}`;
}

export function noteTakebackVote(open: boolean): void {
  if (useTakebackVote.getState().open !== open) useTakebackVote.setState({ open });
}

/** An approved takeback restored `state`'s window: hold it for its player. */
export function holdRestoredWindow(state: GameState | null | undefined): void {
  const heldWindow = windowKeyOf(state);
  if (heldWindow !== null) useTakebackVote.setState({ heldWindow, heldWindowShown: false });
}

/** A takeback vote is open: the table sends no automatic pass at all. */
export function takebackVoteOpen(): boolean {
  return useTakebackVote.getState().open;
}

/**
 * Whether `state`'s window is the one an approved takeback gave back to its
 * player, which the table does not pass again by itself (a pass run the
 * player starts there still passes it). Also ends the hold once the game has
 * moved on from the restored window.
 */
export function restoredWindowHeld(state: GameState | null | undefined): boolean {
  const vote = useTakebackVote.getState();
  if (vote.heldWindow === null) return false;
  const key = windowKeyOf(state);
  if (key === vote.heldWindow) {
    if (!vote.heldWindowShown) useTakebackVote.setState({ heldWindowShown: true });
    return true;
  }
  // Still showing the board from before the takeback: keep holding.
  if (vote.heldWindowShown) useTakebackVote.setState({ heldWindow: null, heldWindowShown: false });
  return false;
}

/** A new game session: nothing carries over. */
export function resetTakebackVote(): void {
  useTakebackVote.setState({ open: false, heldWindow: null, heldWindowShown: false });
}
