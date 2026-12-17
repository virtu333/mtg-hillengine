import type { PlayerId } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";

/** CR 103.4: each player draws a starting hand of seven cards. */
const OPENING_HAND = 7;

export interface ShownCounts {
  hand: number;
  library: number;
}

/**
 * The opponent's hand and library counts as this viewer may see them.
 *
 * Mulligans on the team table are answered by both players at once, and what
 * the opponent did stays hidden until you've kept (OpeningPrompt). A kept
 * hand after mulligans has already put cards on the bottom, so the real
 * counts would tell a player still deciding that the opponent went to five.
 * While this viewer still has an opening decision to make, a short opponent
 * hand shows as a full seven and the cards bottomed show as still in hand.
 */
export function useShownCounts(playerId: PlayerId): ShownCounts {
  const me = usePlayerId();
  const hand = useGameStore((s) => s.gameState?.players[playerId]?.hand.length ?? 0);
  const library = useGameStore((s) => s.gameState?.players[playerId]?.library.length ?? 0);
  const deciding = useGameStore((s) => {
    const wf = s.waitingFor;
    if (wf?.type !== "MulliganDecision" && wf?.type !== "OpeningHandBottomCards") return false;
    const pending: { player: PlayerId }[] = wf.data.pending;
    return pending.some((e) => e.player === me);
  });
  if (playerId === me || !deciding || hand >= OPENING_HAND) return { hand, library };
  const bottomed = OPENING_HAND - hand;
  return { hand: OPENING_HAND, library: Math.max(0, library - bottomed) };
}
