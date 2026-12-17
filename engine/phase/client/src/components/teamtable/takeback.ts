import { usePassRun } from "../../game/passRun.ts";
import { canUndo, useGameStore } from "../../stores/gameStore.ts";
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
 * The takeback the table shows now, or null. None outside the turns of a game
 * (who plays first, the opening hand, sideboarding). An undo shows only while
 * the game can rewind a play now (`canUndo`: a play to rewind, no undo
 * running, no engine recovery); a request shows the rest of the game, since
 * only the server knows what it can take back and answers a request it can't
 * serve.
 */
export function useShownTakeback(): TakebackOffer | null {
  const offer = useTableStore((s) => s.takeback);
  const undoable = useGameStore((s) => canUndo(s));
  const outsidePlay = useGameStore((s) => isOutsidePlay(s.waitingFor));
  if (!offer || outsidePlay) return null;
  return offer.kind === "ask" || undoable ? offer : null;
}
