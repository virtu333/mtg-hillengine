import { pressTakeback, takebackLabel, useShownTakeback } from "./takeback.ts";

/**
 * The visible way to take back a play, just above the main button: undo in a
 * game on this device (once there is a play to rewind), a request to the
 * opponent in a teammate game. Hidden where table help is off.
 */
export function TakebackButton({ opponentName }: { opponentName: string }) {
  const offer = useShownTakeback();
  if (!offer) return null;
  return (
    <button
      type="button"
      className="tt-pill tt-takeback"
      data-takeback=""
      title={offer.kind === "ask" ? `Ask ${opponentName} to let you take back your last play` : "Take back your last play"}
      onClick={(e) => {
        // One click, one takeback: a double-click must not rewind two plays.
        if (e.detail > 1) return;
        // Focus left here would let Space click it again.
        e.currentTarget.blur();
        pressTakeback();
      }}
    >
      {takebackLabel(offer)}
      <span className="tt-mk">Z</span>
    </button>
  );
}
