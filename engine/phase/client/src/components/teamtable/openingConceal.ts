import type { GameState, PlayerId, WaitingFor } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";

/** CR 103.4: each player draws a starting hand of seven cards. */
const OPENING_HAND = 7;

export interface ShownCounts {
  hand: number;
  library: number;
}

/**
 * Mulligans on the team table are answered by both players at once, and what
 * the opponent did stays hidden until you've kept (OpeningPrompt). True while
 * `viewer` still has an opening decision to make, so another player's opening
 * (their redraws, the cards they bottomed) is not shown to them.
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

/** The counts a player's piles show to `viewer` (see `useShownCounts`). */
export function shownCounts(state: GameState | null | undefined, viewer: PlayerId, playerId: PlayerId): ShownCounts {
  const hand = state?.players[playerId]?.hand.length ?? 0;
  const library = state?.players[playerId]?.library.length ?? 0;
  if (playerId === viewer || !openingHidesOthers(state?.waiting_for, viewer) || hand >= OPENING_HAND) return { hand, library };
  // A kept hand after mulligans has already put cards on the bottom: show
  // them as still in hand, so the counts don't say the opponent went to five.
  const bottomed = OPENING_HAND - hand;
  return { hand: OPENING_HAND, library: Math.max(0, library - bottomed) };
}

/** The opponent's hand and library counts as this viewer may see them. */
export function useShownCounts(playerId: PlayerId): ShownCounts {
  const me = usePlayerId();
  const hand = useGameStore((s) => shownCounts(s.gameState, me, playerId).hand);
  const library = useGameStore((s) => shownCounts(s.gameState, me, playerId).library);
  return { hand, library };
}
