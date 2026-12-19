import { usePassRun } from "../../game/passRun.ts";
import { getCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { canUndo, hasUndoableHistory, useGameStore } from "../../stores/gameStore.ts";
import { cancelPassPress, isOutsidePlay } from "./passPress.ts";
import { useTableStore } from "./tableStore.ts";

/**
 * What taking back a play does on this table: `undo` rewinds a game on this
 * device at once; `ask` asks the opponent to approve it (a teammate game).
 */
export interface TakebackOffer {
  kind: "undo" | "ask";
  run: () => void;
}

/** The words for a takeback, on the button, in the keys sheet and the menu. */
export function takebackLabel(offer: Pick<TakebackOffer, "kind">): string {
  return offer.kind === "ask" ? "Ask for a takeback" : "Take back";
}

/**
 * The takeback the table offers now, or null: the same answer for the button
 * and for Z. None outside the turns of a game (who plays first, the opening
 * hand, sideboarding), and none while the player's own play is under way
 * (Cancel takes that back). A request (teammate game) is offered the rest of the
 * game, since only the server knows what it can take back and answers a
 * request it can't serve. An undo (game on this device) is offered while the
 * game holds a play to rewind (`hasUndoableHistory`); `ready` says whether
 * it can run this moment (no undo running, no engine recovery: `canUndo`).
 */
function offerNow(store: GameStoreState, offer: TakebackOffer | null): { offer: TakebackOffer; ready: boolean } | null {
  if (!offer || isOutsidePlay(store.waitingFor)) return null;
  // The player's own play under way (targets, costs, paying) is left with
  // Cancel. The opponent may be shown nothing of it yet, so a request would
  // announce it.
  if (store.gameState?.has_pending_cast && getCanActForWaitingState()) return null;
  if (offer.kind === "ask") return { offer, ready: true };
  if (!hasUndoableHistory(store)) return null;
  return { offer, ready: canUndo(store) };
}

type GameStoreState = ReturnType<typeof useGameStore.getState>;

/**
 * Z and the Take back button. Does nothing where the table offers no
 * takeback now. A held pass or a pass run stops first: the takeback puts
 * back a window the run would pass again at once.
 */
export function pressTakeback(): void {
  const now = offerNow(useGameStore.getState(), useTableStore.getState().takeback);
  if (!now?.ready) return;
  stopPassingForTakeback();
  now.offer.run();
}

/**
 * Ends a pending held press and a pass run on this client. A takeback puts
 * back an earlier position, and a run armed for the board before it must not
 * pass a window on the restored one. Both seats call it: the asker on asking,
 * the other seat when the request arrives and when it approves (the server
 * sends the restored position before it says the takeback was approved, so
 * clearing on that notice alone would be too late).
 */
export function stopPassingForTakeback(): void {
  cancelPassPress();
  usePassRun.getState().cancel();
}

/**
 * The takeback the table shows, and whether it can be pressed this moment.
 * The button stays (disabled) while an undo runs, so a second click of a
 * double-click lands on it and not on whatever is under it.
 */
export function useShownTakeback(): { offer: TakebackOffer; ready: boolean } | null {
  const offer = useTableStore((s) => s.takeback);
  // A string, so the store only redraws the button when the answer changes.
  const shown = useGameStore((s) => {
    const now = offerNow(s, offer);
    return now ? (now.ready ? "ready" : "busy") : null;
  });
  if (!offer || !shown) return null;
  return { offer, ready: shown === "ready" };
}
