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
  /**
   * Known to all players (Duress, Courser of Kruphix, a card Subtlety put on
   * top), not only to this viewer.
   */
  shared: boolean;
  /**
   * The rules show it to this viewer right now: a reveal still in effect
   * (Courser of Kruphix's top, a hand played revealed), a look still under
   * way, or a standing permission to look at your own top card (Bolas's
   * Citadel). These show in every assist mode; the other known cards are
   * remembered from earlier.
   */
  shownNow: boolean;
}

/**
 * The known cards among `ids`, the pile of `player`, in pile order. `viewer`
 * is the seat this state was projected for.
 */
export function knownCardsIn(
  gameState: GameState | null | undefined,
  ids: readonly ObjectId[] | null | undefined,
  player: PlayerId,
  pile: "hand" | "library",
  viewer?: PlayerId | null,
): KnownPileCard[] {
  if (!gameState || !ids) return [];
  const revealedNow = new Set<ObjectId>(gameState.revealed_cards ?? []);
  const publicIds = new Set<ObjectId>([...revealedNow, ...(gameState.public_revealed_cards ?? [])]);
  // The engine sends the private look window only to the looker.
  const lookingNow = new Set<ObjectId>(gameState.private_look_ids ?? []);
  const ownTopLook =
    pile === "library" && viewer === player && gameState.players[player]?.can_look_at_top_of_library === true;
  const known: KnownPileCard[] = [];
  ids.forEach((id, index) => {
    const object = gameState.objects[id];
    if (object?.display_visible_to_viewer !== true) return;
    known.push({
      id,
      index,
      shared: publicIds.has(id) || object.display_known_to_every_seat === true,
      shownNow: revealedNow.has(id) || lookingNow.has(id) || (ownTopLook && index === 0),
    });
  });
  return known;
}

/** A player's hand or library: its known cards, in pile order. */
export function knownPileCards(
  gameState: GameState | null | undefined,
  player: PlayerId,
  pile: "hand" | "library",
  viewer?: PlayerId | null,
): KnownPileCard[] {
  return knownCardsIn(gameState, gameState?.players[player]?.[pile], player, pile, viewer);
}

/**
 * The known cards the table keeps drawing: all of them when the match keeps
 * known cards (`useAssist().features.knownCards`), otherwise only the ones
 * shown right now. Remembering the rest is then up to the player.
 */
export function knownCardsToDraw(known: KnownPileCard[], keepKnownCards: boolean): KnownPileCard[] {
  return keepKnownCards ? known : known.filter((card) => card.shownNow);
}

/** The top card of a player's library, when this viewer knows it. */
export function knownLibraryTop(
  gameState: GameState | null | undefined,
  player: PlayerId,
  viewer?: PlayerId | null,
): KnownPileCard | null {
  const top = knownPileCards(gameState, player, "library", viewer)[0];
  return top?.index === 0 ? top : null;
}
