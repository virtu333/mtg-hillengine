import type { PlayerId, WaitingFor } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";

/**
 * Mulligans on the team table are answered by both players at once, and what
 * the opponent did stays hidden until you've kept (OpeningPrompt). True while
 * `viewer` still has an opening decision to make. The engine's view already
 * shows another player's opening as an undecided seven (hand, library,
 * mulligan count); this keeps the table from animating their redraws or
 * opening the read panel on them meanwhile.
 */
export function openingHidesOthers(waitingFor: WaitingFor | null | undefined, viewer: PlayerId): boolean {
  if (waitingFor?.type !== "MulliganDecision" && waitingFor?.type !== "OpeningHandBottomCards") return false;
  const pending: { player: PlayerId }[] = waitingFor.data.pending;
  return pending.some((e) => e.player === viewer);
}

/** `openingHidesOthers` for this viewer and the live game. */
export function useOpeningHidesOthers(): boolean {
  const me = usePlayerId();
  return useGameStore((s) => openingHidesOthers(s.waitingFor, me));
}
