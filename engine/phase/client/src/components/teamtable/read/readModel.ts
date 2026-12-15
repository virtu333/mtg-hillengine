import type { GameEvent, GameObject, GameState, PlayerId } from "../../../adapter/types.ts";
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
  /** Their draw count when a copy first left their hand in view after the mark (played, discarded). */
  left?: number;
  /** A card left their hand unseen after the mark (put back on the library, exiled face down). */
  unseen?: boolean;
}

/**
 * How a mark fared when their hand was seen. "has_now", "had_later" and
 * "unclear" are honest blanks: they drew, or a card left unseen, so the
 * panel can't tell whether they held the card when the mark was made.
 */
export type Verdict = "right" | "had" | "has_now" | "had_later" | "unclear" | "called" | "missed";

export interface CheckLine {
  name: string;
  verdict: Verdict;
  /** Draws between the mark and the first sign they held the card. */
  since: number;
}

/** Card names compare by their front face, case-insensitively. */
export function cardKey(name: string): string {
  return frontName(name).toLowerCase();
}

function frontName(name: string): string {
  return name.split(" // ")[0].trim();
}

/** Every card the team's lists name, by key: how a card on the table is matched to a list. */
export function listKeys(decks: readonly Pick<FeedDeck, "main" | "sideboard">[]): Set<string> {
  const keys = new Set<string>();
  for (const deck of decks) for (const entry of [...deck.main, ...deck.sideboard]) keys.add(cardKey(entry.name));
  return keys;
}

/**
 * The names a card on the table may go by. A card shows one face at a time:
 * an Adventure or Omen cast shows its spell, a modal card played as its back
 * face shows that face, a split card may show one half. The engine keeps the
 * other face or half in `back_face`, so both are listed, the face shown first.
 */
export function objectNames(obj: Pick<GameObject, "name" | "back_face">): { key: string; name: string }[] {
  const names = [{ key: cardKey(obj.name), name: frontName(obj.name) }];
  const other = obj.back_face?.name;
  if (other && cardKey(other) !== names[0].key) names.push({ key: cardKey(other), name: frontName(other) });
  return names;
}

/**
 * The name a card goes by on the lists (which name a card by its front face):
 * the face shown, unless only its other face is listed.
 */
export function listedName(obj: Pick<GameObject, "name" | "back_face">, listed?: ReadonlySet<string>): { key: string; name: string } {
  const names = objectNames(obj);
  return (listed && names.find((n) => listed.has(n.key))) || names[0];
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
export function publicCards(
  gameState: GameState | null | undefined,
  player: PlayerId,
  listed?: ReadonlySet<string>,
): Map<string, { name: string; count: number }> {
  const seen = new Map<string, { name: string; count: number }>();
  if (!gameState) return seen;
  for (const obj of Object.values(gameState.objects)) {
    if (!obj || obj.owner !== player || !PUBLIC_ZONES.has(obj.zone)) continue;
    if (obj.is_token || obj.is_copy || obj.face_down || obj.display_visible_to_viewer === false || !obj.name) continue;
    const { key, name } = listedName(obj, listed);
    const entry = seen.get(key);
    if (entry) entry.count += 1;
    else seen.set(key, { name, count: 1 });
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

function namesOf(gameState: GameState, ids: number[], listed?: ReadonlySet<string>): Map<string, number> {
  const out = new Map<string, number>();
  for (const id of ids) {
    const obj = gameState.objects[id];
    if (!obj?.name) continue;
    const { key } = listedName(obj, listed);
    out.set(key, (out.get(key) ?? 0) + 1);
  }
  return out;
}

/** The opponent's hidden cards that the engine shows this viewer. */
export function hiddenKnown(
  gameState: GameState | null | undefined,
  player: PlayerId,
  viewer: PlayerId,
  listed?: ReadonlySet<string>,
): HiddenKnown {
  const empty: HiddenKnown = { hand: new Map(), library: new Map(), top: null, handSize: 0, librarySize: 0, unknownInHand: 0 };
  if (!gameState) return empty;
  const p = gameState.players[player];
  if (!p) return empty;
  const hand = knownPileCards(gameState, player, "hand", viewer);
  const library = knownPileCards(gameState, player, "library", viewer);
  const topCard = library[0]?.index === 0 ? gameState.objects[library[0].id] : undefined;
  return {
    hand: namesOf(gameState, hand.map((c) => c.id), listed),
    library: namesOf(gameState, library.map((c) => c.id), listed),
    top: topCard?.name ? listedName(topCard, listed) : null,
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
 * The hover note for a row. Copies already known in their hand are said as
 * known; the odds are only ever for a copy among the cards you can't see.
 */
export function oddsLines(row: DeckRow, seen: number, known: HiddenKnown, pool: number): string[] {
  if (row.group === "Sideboard") return ["In their sideboard. They may have brought it in."];
  if (known.handSize === 0) return ["Their hand is empty."];
  const held = known.hand.get(row.key) ?? 0;
  const lines = held === 0 ? [] : [held === 1 ? "One is in their hand. You've seen it." : `${held} are in their hand. You've seen them.`];
  if (known.unknownInHand === 0) return held > 0 ? lines : ["Not in their hand: every card there is known."];
  const left = Math.max(0, row.count - seen - held - (known.library.get(row.key) ?? 0));
  if (left === 0) return [...lines, held > 0 ? "Every other copy is accounted for." : "Every copy is accounted for."];
  const chance = Math.round(100 * chanceInHand(left, pool, known.unknownInHand));
  return [...lines, `By count alone, ${chance}% they hold ${held > 0 ? "another" : "one"}.`, `${left} of ${row.count} not seen yet.`];
}

/**
 * Their draw count at the first sign they held the card after the mark: a
 * copy leaving their hand in view, or a copy in their hand now. Null if
 * neither happened.
 */
function heldAt(mark: ReadMark, inHand: boolean, drawsNow: number): number | null {
  if (mark.left != null) return mark.left;
  return inHand ? drawsNow : null;
}

/**
 * How a mark fared when their whole hand was seen. They held the card when
 * the mark was made only if it showed (left their hand, or sits in it now)
 * before they drew again. If they drew first, the card may be one of those
 * draws: the live panel can't tell, so it says so instead of grading. A card
 * that never showed was not there, unless a card left their hand unseen.
 */
export function verdictFor(mark: ReadMark, inHand: boolean, drawsNow: number): Verdict {
  const at = heldAt(mark, inHand, drawsNow);
  if (at != null) {
    if (at - mark.draws <= 0) return mark.mark === "up" ? "called" : "had";
    return mark.left != null ? "had_later" : "has_now";
  }
  if (mark.unseen) return "unclear";
  return mark.mark === "up" ? "missed" : "right";
}

export function checkLines(
  marks: Readonly<Record<string, ReadMark & { name: string }>>,
  inHand: ReadonlyMap<string, number>,
  drawsNow: number,
): CheckLine[] {
  return Object.entries(marks).map(([key, mark]) => {
    const held = (inHand.get(key) ?? 0) > 0;
    return {
      name: mark.name,
      verdict: verdictFor(mark, held, drawsNow),
      since: Math.max(0, (heldAt(mark, held, drawsNow) ?? drawsNow) - mark.draws),
    };
  });
}

export function verdictText(line: CheckLine): string {
  switch (line.verdict) {
    case "right":
      return "Right";
    case "had":
      return "They had it";
    case "has_now":
      return `Has it now, ${line.since} ${line.since === 1 ? "draw" : "draws"} since your mark`;
    case "had_later":
      return `Had it ${line.since} ${line.since === 1 ? "draw" : "draws"} after your mark`;
    case "unclear":
      return "Can't tell: a card left their hand unseen";
    case "called":
      return "Called it";
    case "missed":
      return "Not there";
  }
}

export interface HandMoves {
  /** Cards that reached their hand unseen: draws, and anything else the hand grew by. */
  draws: number;
  /**
   * Cards that left their hand in view, with how many of this update's draws
   * came before each. `keys` are every name the card goes by (see objectNames):
   * a card cast as its Adventure still answers to its creature's name.
   */
  left: { keys: string[]; after: number }[];
  /** Cards that left their hand unseen. */
  unseenLeft: number;
}

/**
 * What happened to `player`'s hand in one engine update, as this seat saw
 * it. Draws come from the events. A card leaving the hand in view (cast,
 * played, discarded) is named by its zone-change event and the card where it
 * landed. The rest is the hand's size: growth beyond draws and cards returned
 * in view counts as more unseen arrivals (put before the departures, so a
 * departure is never graded as held before a draw it may have followed), and
 * shrinkage beyond the departures in view is cards that left unseen.
 */
export function handMoves(
  events: readonly GameEvent[],
  next: GameState,
  player: PlayerId,
  handBefore: number | null,
): HandMoves {
  let drawn = 0;
  let cameBack = 0;
  const left: { keys: string[]; after: number }[] = [];
  for (const event of events) {
    if (event.type === "CardDrawn" && event.data.player_id === player) {
      drawn += 1;
      continue;
    }
    if (event.type !== "ZoneChanged") continue;
    const { object_id: id, from, to } = event.data;
    if ((from === "Hand") === (to === "Hand")) continue;
    const obj = next.objects[id];
    if (!obj || obj.owner !== player || obj.face_down || obj.display_visible_to_viewer === false || !obj.name) continue;
    if (to === "Hand") cameBack += 1;
    else left.push({ keys: objectNames(obj).map((n) => n.key), after: drawn });
  }
  const handNow = next.players[player]?.hand.length ?? 0;
  const rest = handBefore == null ? 0 : handNow - handBefore - drawn - cameBack + left.length;
  const extra = Math.max(0, rest);
  return {
    draws: drawn + extra,
    left: left.map((move) => ({ ...move, after: move.after + extra })),
    unseenLeft: Math.max(0, -rest),
  };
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
