import { useEffect, useMemo, useRef } from "react";

import { useGameStore } from "../../stores/gameStore.ts";

/** A click this soon after a new prompt arrived is dropped. */
export const PROMPT_SETTLE_MS = 400;

/**
 * For buttons that answer a prompt (Done, a player or stack target): returns
 * a check that drops a click carried over from the previous prompt. The second
 * click of a double-click never acts, and neither does any click within
 * PROMPT_SETTLE_MS of a new prompt arriving, so a double-click on Done for one
 * scry can't also answer the next scry. Cards on the table get the same
 * protection in TableCard.
 */
export function usePromptClickGuard(promptKey?: string): (event: { detail: number }) => boolean {
  const waitingFor = useGameStore((s) => s.waitingFor);
  // The prompt's content, not the object: an unrelated state update that
  // repeats the same prompt doesn't restart the wait. A prompt both players
  // answer at once passes its own part as `promptKey`, so the opponent's
  // answer doesn't restart it either.
  const whole = useMemo(() => (waitingFor ? JSON.stringify(waitingFor) : ""), [waitingFor]);
  const key = promptKey ?? whole;
  // The prompt showing when the table mounts (a reload) has no click to carry over.
  const arrivedAt = useRef(Number.NEGATIVE_INFINITY);
  const seen = useRef(key);
  useEffect(() => {
    if (seen.current === key) return;
    seen.current = key;
    arrivedAt.current = performance.now();
  }, [key]);
  return (event) => event.detail <= 1 && performance.now() - arrivedAt.current >= PROMPT_SETTLE_MS;
}
