import type { GameState, ObjectId, PlayerId } from "../adapter/types.ts";

/**
 * A card in a hidden pile (a hand or a library) whose identity the engine
 * projected to this viewer: revealed to everyone, looked at by this viewer
 * (Mishra's Bauble, Deep-Cavern Bat), or remembered from an earlier reveal.
 *
 * The engine decides all of this per viewer (`display_visible_to_viewer`): a
 * known library card that is drawn stays known in the hand, and a shuffle or
 * reorder drops what it makes uncertain, so the next state is always the
 * truth. Nothing here is inferred or carried between states.
 */
export interface KnownPileCard {
  id: ObjectId;
  /** Position in the pile: hand order, or 0 for the top of a library. */
  index: number;
  /** Revealed to all players (Duress, Courser of Kruphix), not only to this viewer. */
  shared: boolean;
}

/** The pile's known cards, in pile order. */
export function knownPileCards(
  gameState: GameState | null | undefined,
  player: PlayerId,
  pile: "hand" | "library",
): KnownPileCard[] {
  const ids = gameState?.players[player]?.[pile];
  if (!gameState || !ids) return [];
  const publicIds = new Set<ObjectId>([
    ...(gameState.revealed_cards ?? []),
    ...(gameState.public_revealed_cards ?? []),
  ]);
  const known: KnownPileCard[] = [];
  ids.forEach((id, index) => {
    if (gameState.objects[id]?.display_visible_to_viewer !== true) return;
    known.push({ id, index, shared: publicIds.has(id) });
  });
  return known;
}

/** The top card of a player's library, when this viewer knows it. */
export function knownLibraryTop(
  gameState: GameState | null | undefined,
  player: PlayerId,
): KnownPileCard | null {
  const top = knownPileCards(gameState, player, "library")[0];
  return top?.index === 0 ? top : null;
}
