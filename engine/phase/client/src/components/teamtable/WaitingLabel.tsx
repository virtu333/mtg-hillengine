import { useLayoutEffect, useRef, useState } from "react";

import { useGameStore } from "../../stores/gameStore.ts";
import { passWindowKey } from "./passPress.ts";

/** The wait shows its length only once it is longer than a usual think. */
export const WAIT_CLOCK_AFTER_S = 10;

/** `m:ss`. */
export function waitClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/**
 * "Waiting for Ana", and after a while how long since she last did something
 * that changed the window (a spell, a step, a choice): "Waiting for Ana · 0:42".
 * A long count with no "away" notice means she is connected and thinking.
 * Its own component, so the clock's tick redraws only this text.
 */
export function WaitingLabel({ name }: { name: string }) {
  const windowKey = useGameStore(passWindowKey);
  const since = useRef(performance.now());
  const [seconds, setSeconds] = useState(0);
  // Before paint, so a new window never shows the old count for a frame.
  useLayoutEffect(() => {
    since.current = performance.now();
    setSeconds(0);
    const timer = window.setInterval(() => setSeconds((performance.now() - since.current) / 1000), 1000);
    return () => window.clearInterval(timer);
  }, [windowKey]);
  return (
    <>
      Waiting for {name}
      {seconds >= WAIT_CLOCK_AFTER_S && <span className="tt-wait-clock" data-wait-clock="">{` · ${waitClock(seconds)}`}</span>}
    </>
  );
}
