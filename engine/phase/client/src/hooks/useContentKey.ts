import { useMemo } from "react";

/**
 * A prompt's content as a string. The store hands out a new `waitingFor`
 * object on every state update, and the opponent changing a stop is a state
 * update that repeats the viewer's prompt unchanged. Picks made so far are
 * kept or reset by this key, not by the object, so a repeated prompt doesn't
 * throw them away.
 */
export function useContentKey(value: unknown): string {
  return useMemo(() => (value == null ? "" : JSON.stringify(value)), [value]);
}
