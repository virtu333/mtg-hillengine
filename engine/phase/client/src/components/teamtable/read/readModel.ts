import type { GameState, PlayerId } from "../../../adapter/types.ts";
import type { FeedDeck } from "../../../types/feed.ts";
import { knownPileCards } from "../../../viewmodel/knownCards.ts";

/**
 * Team table (mtg-hillengine fork): the hand-reading practice panel's model.
 *
 * The panel lists the cards the opponent is likely on, lets the player rule
 * cards out or lean on them, and checks those reads when their hand is seen.
 * Everything here reads only what this seat may see: their public cards, and the
 * hidden cards the engine projected to this viewer (knownCards.ts). Nothing is
 * inferred from hidden ids.
 */

/** A player's read on one card name. */
export type Mark = "out" | "up" | "down";

export interface ReadMark {
  mark: Mark;
  /** Turn number when the mark was made. */
  turn: number;
  /** Optional reason, one line. */
  why: string;
  /** Their draw count when the mark was made: the read ages with each draw. */
  draws: number;
  /** Copies of the card seen in public when the mark was made. */
  seen: number;
}

/** How a mark fared when their hand was seen. */
export type Verdict = "right" | "had" | "has_now" | "called" | "missed";

export interface CheckLine {
  name: string;
  verdict: Verdict;
  /** Draws between the mark and the check (for "has it now"). */
  since: number;
}

/** Card names compare by their front face, case-insensitively. */
export function cardKey(name: string): string {
  return name.split(" // ")[0].trim().toLowerCase();
}

export type RowGroup = "Sideboard" | "Creatures" | "Spells" | "Lands" | "Other cards";

export interface DeckRow {
  key: string;
  name: string;
  count: number;
  group: RowGroup;
}

/** What the panel needs to know about a card name to place its row. */
export interface CardInfo {
  types: readonly string[];
}

function groupFor(info: CardInfo | undefined): RowGroup {
  const types = info?.types ?? [];
  if (types.includes("Land")) return "Lands";
  if (types.includes("Creature")) return "Creatures";
  return "Spells";
}

const GROUP_ORDER: RowGroup[] = ["Other cards", "Sideboard", "Creatures", "Spells", "Lands"];

/**
 * The rows of a list, in a stable order: group, then the list's own order.
 * The sideboard comes first after game 1, since that is where the news is.
 * Cards they have shown that the list lacks are listed on top as "Other cards".
 */
export function deckRows(
  deck: Pick<FeedDeck, "main" | "sideboard"> | null,
  info: ReadonlyMap<string, CardInfo>,
  gameNumber: number,
  shown: ReadonlyMap<string, { name: string; count: number }>,
): DeckRow[] {
  const rows: DeckRow[] = [];
  const listed = new Set<string>();
  const add = (name: string, count: number, group: RowGroup | null) => {
    const key = cardKey(name);
    const existing = rows.find((row) => row.key === key);
    if (existing) {
      existing.count += count;
      return;
    }
    listed.add(key);
    rows.push({ key, name: name.split(" // ")[0].trim(), count, group: group ?? groupFor(info.get(key)) });
  };
  for (const entry of deck?.main ?? []) add(entry.name, entry.count, null);
  if (gameNumber > 1) for (const entry of deck?.sideboard ?? []) add(entry.name, entry.count, "Sideboard");
  else for (const entry of deck?.sideboard ?? []) listed.add(cardKey(entry.name));
  for (const [key, card] of shown) {
    if (listed.has(key)) continue;
    rows.push({ key, name: card.name, count: card.count, group: "Other cards" });
  }
  return rows
    .map((row, index) => ({ row, index }))
    .sort((a, b) => GROUP_ORDER.indexOf(a.row.group) - GROUP_ORDER.indexOf(b.row.group) || a.index - b.index)
    .map(({ row }) => row);
}

/** Zones whose cards everyone sees. */
const PUBLIC_ZONES = new Set(["Battlefield", "Graveyard", "Exile", "Stack"]);

/**
 * The opponent's cards everyone can see right now, by name: their battlefield,
 * graveyard, face-up exile and spells on the stack. Tokens and copies are not
 * cards from their list and are left out.
 */
export function publicCards(gameState: GameState | null | undefined, player: PlayerId): Map<string, { name: string; count: number }> {
  const seen = new Map<string, { name: string; count: number }>();
  if (!gameState) return seen;
  for (const obj of Object.values(gameState.objects)) {
    if (!obj || obj.owner !== player || !PUBLIC_ZONES.has(obj.zone)) continue;
    if (obj.is_token || obj.is_copy || obj.face_down || obj.display_visible_to_viewer === false || !obj.name) continue;
    const key = cardKey(obj.name);
    const entry = seen.get(key);
    if (entry) entry.count += 1;
    else seen.set(key, { name: obj.name.split(" // ")[0].trim(), count: 1 });
  }
  return seen;
}

export interface HiddenKnown {
  /** Known cards in their hand, by key. */
  hand: Map<string, number>;
  /** Known cards in their library, by key (the top one included). */
  library: Map<string, number>;
  /** Their top card, when this viewer knows it. */
  top: { key: string; name: string } | null;
  handSize: number;
  librarySize: number;
  /** Cards in their hand this viewer can't name. */
  unknownInHand: number;
}

function namesOf(gameState: GameState, ids: number[]): Map<string, number> {
  const out = new Map<string, number>();
  for (const id of ids) {
    const name = gameState.objects[id]?.name;
    if (!name) continue;
    const key = cardKey(name);
    out.set(key, (out.get(key) ?? 0) + 1);
  }
  return out;
}

/** The opponent's hidden cards that the engine shows this viewer. */
export function hiddenKnown(gameState: GameState | null | undefined, player: PlayerId, viewer: PlayerId): HiddenKnown {
  const empty: HiddenKnown = { hand: new Map(), library: new Map(), top: null, handSize: 0, librarySize: 0, unknownInHand: 0 };
  if (!gameState) return empty;
  const p = gameState.players[player];
  if (!p) return empty;
  const hand = knownPileCards(gameState, player, "hand", viewer);
  const library = knownPileCards(gameState, player, "library", viewer);
  const topCard = library[0]?.index === 0 ? gameState.objects[library[0].id] : undefined;
  return {
    hand: namesOf(gameState, hand.map((c) => c.id)),
    library: namesOf(gameState, library.map((c) => c.id)),
    top: topCard?.name ? { key: cardKey(topCard.name), name: topCard.name } : null,
    handSize: p.hand.length,
    librarySize: p.library.length,
    unknownInHand: p.hand.length - hand.length,
  };
}

/**
 * The team's decks ordered by how well each explains what they have shown:
 * fewest shown copies the list can't hold first, then most shown copies it
 * does hold, then the feed's own order. Returns the names.
 */
export function rankDecks(decks: readonly FeedDeck[], shown: ReadonlyMap<string, { count: number }>): string[] {
  const scored = decks.map((deck, index) => {
    const copies = new Map<string, number>();
    for (const entry of [...deck.main, ...deck.sideboard]) {
      const key = cardKey(entry.name);
      copies.set(key, (copies.get(key) ?? 0) + entry.count);
    }
    let missing = 0;
    let held = 0;
    for (const [key, card] of shown) {
      const have = copies.get(key) ?? 0;
      missing += Math.max(0, card.count - have);
      held += Math.min(card.count, have);
    }
    return { name: deck.name, missing, held, index };
  });
  scored.sort((a, b) => a.missing - b.missing || b.held - a.held || a.index - b.index);
  const names: string[] = [];
  for (const entry of scored) if (!names.includes(entry.name)) names.push(entry.name);
  return names;
}

/**
 * By count alone: the chance that `hand` unknown cards drawn from a pool of
 * `pool` hold at least one of `copies`. Hypergeometric, no reads applied.
 */
export function chanceInHand(copies: number, pool: number, hand: number): number {
  if (copies <= 0 || hand <= 0 || pool <= 0) return 0;
  if (copies >= pool || hand >= pool) return 1;
  let none = 1;
  for (let i = 0; i < hand; i += 1) {
    none *= (pool - copies - i) / (pool - i);
    if (none <= 0) return 1;
  }
  return 1 - none;
}

/**
 * How a mark fared when their whole hand was seen. A ruled-out card they hold
 * after drawing since the mark may have been drawn later ("has it now"); the
 * after-match review can tell, the live panel can't. A likely card counts as
 * called if they hold it, or showed a copy since the mark.
 */
export function verdictFor(mark: ReadMark, inHand: boolean, seenNow: number, drawsNow: number): CheckLine["verdict"] {
  const since = Math.max(0, drawsNow - mark.draws);
  if (mark.mark === "up") return inHand || seenNow > mark.seen ? "called" : "missed";
  if (!inHand) return "right";
  return since > 0 ? "has_now" : "had";
}

export function checkLines(
  marks: Readonly<Record<string, ReadMark & { name: string }>>,
  inHand: ReadonlyMap<string, number>,
  seen: ReadonlyMap<string, { count: number }>,
  drawsNow: number,
): CheckLine[] {
  return Object.entries(marks).map(([key, mark]) => ({
    name: mark.name,
    verdict: verdictFor(mark, (inHand.get(key) ?? 0) > 0, seen.get(key)?.count ?? 0, drawsNow),
    since: Math.max(0, drawsNow - mark.draws),
  }));
}

export function verdictText(line: CheckLine): string {
  switch (line.verdict) {
    case "right":
      return "Right";
    case "had":
      return "They had it";
    case "has_now":
      return `Has it now, ${line.since} ${line.since === 1 ? "draw" : "draws"} since your mark`;
    case "called":
      return "Called it";
    case "missed":
      return "Not there";
  }
}

/**
 * Track which of their unknown hand cards arrived after their hand was last fully
 * known, stamped with the turn. `slots` is null until a full look; it goes
 * back to null if it stops matching the hand (a shuffle, a swap).
 */
export function nextSlots(slots: readonly number[] | null, prevUnknown: number, unknownNow: number, turn: number): number[] | null {
  if (slots == null) return null;
  if (unknownNow === 0) return [];
  let next = [...slots];
  if (unknownNow > prevUnknown) for (let i = prevUnknown; i < unknownNow; i += 1) next.push(turn);
  else if (unknownNow < prevUnknown) next = next.slice(prevUnknown - unknownNow);
  return next.length === unknownNow ? next : null;
}
