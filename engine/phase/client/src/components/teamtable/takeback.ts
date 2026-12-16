import { usePassRun } from "../../game/passRun.ts";
import { hasUndoableHistory, useGameStore } from "../../stores/gameStore.ts";
import { cancelPassPress } from "./passPress.ts";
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
 * Z and the Take back button. A held pass or a pass run stops first: the
 * takeback puts back a window the run would pass again at once.
 */
export function pressTakeback(): void {
  const offer = useTableStore.getState().takeback;
  if (!offer) return;
  cancelPassPress();
  usePassRun.getState().cancel();
  offer.run();
}

/**
 * The takeback the table shows now, or null. An undo shows only while the
 * game holds a play it can rewind (and no undo is running); a request shows
 * for the whole game, since only the server knows what it can take back and
 * answers a request it can't serve.
 */
export function useShownTakeback(): TakebackOffer | null {
  const offer = useTableStore((s) => s.takeback);
  const undoable = useGameStore((s) => hasUndoableHistory(s) && s.pendingUndoId === null);
  if (!offer) return null;
  return offer.kind === "ask" || undoable ? offer : null;
}
