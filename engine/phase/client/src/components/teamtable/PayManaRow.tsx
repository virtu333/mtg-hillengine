import { lastAutomaticSpellPaymentMode, usePreferencesStore } from "../../stores/preferencesStore.ts";

/**
 * The table Settings' payment switch, the same setting as Spell payment in
 * Phase's dialog: tap your own lands for each spell ("By hand", the team default),
 * or let the engine tap them ("Auto"). With "By hand", Pay in the payment
 * panel still taps whatever is left.
 */
export function PayManaRow() {
  const mode = usePreferencesStore((s) => s.spellPaymentMode);
  const setMode = usePreferencesStore((s) => s.setSpellPaymentMode);
  const byHand = mode === "manual";
  return (
    <div className="tt-set-row">
      <span>Pay mana</span>
      <span className="tt-m-seg" role="group" aria-label="Pay mana">
        <button type="button" className={`tt-m-opt${byHand ? " on" : ""}`} aria-pressed={byHand} onClick={() => setMode("manual")}>
          By hand
        </button>
        <button
          type="button"
          className={`tt-m-opt${byHand ? "" : " on"}`}
          aria-pressed={!byHand}
          // "Ask before sacrificing" (Settings) is automatic too: keep it, and
          // come back to it from By hand.
          onClick={() => { if (byHand) setMode(lastAutomaticSpellPaymentMode()); }}
        >
          Auto
        </button>
      </span>
    </div>
  );
}
