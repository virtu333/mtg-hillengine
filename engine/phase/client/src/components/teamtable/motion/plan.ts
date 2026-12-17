import type { GameEvent, GameObject, GameState, ObjectId, PlayerId, Zone } from "../../../adapter/types.ts";
import { openingHidesOthers } from "../openingConceal.ts";

/**
 * What one engine update should look like on the table. Presentation only:
 * it reads the public difference between two boards (zones, life, P/T,
 * counters, the stack) and never infers anything the engine didn't show.
 *
 * Hidden-information rule: a card entering or leaving a hidden zone (a
 * library, the opponent's hand) moves to or from that zone's anchor, the
 * middle of the pile or fan, never a particular slot: animating from the
 * slot a card sat in would show how long they had held it.
 *
 * On a team server the cards of a hidden pile that this screen can't identify
 * come under position ids (see isSlotId), so a card leaving or joining such a
 * pile has no object on that side. The zone-change events this screen is
 * shown name the pile it came from or went to, and the draws and put-backs it
 * isn't shown are read from the piles' sizes.
 */

/**
 * The engine's position ids for unidentified cards in hidden piles start here
 * (concealment.rs SLOT_ID_BASE, 2^48). They name a place in a pile, not a
 * card: every draw shifts them, so they are counted and never followed.
 */
const SLOT_ID_BASE = 2 ** 48;

export function isSlotId(id: number): boolean {
  return id >= SLOT_ID_BASE;
}

export type PileZone = "library" | "graveyard" | "exile" | "hand";
/** "library:0", "hand:1"… Matches data-motion-anchor on the table. */
export type AnchorKey = `${PileZone}:${number}`;

export type Place =
  /** The middle of a pile or a hand. */
  | { kind: "anchor"; anchor: AnchorKey }
  /** Where this object's element is (a token's source, an ability's source). */
  | { kind: "object"; id: ObjectId }
  /** Nowhere in particular: fade in or out where it stands. */
  | { kind: "fade" }
  /** Shown elsewhere on the table by its own element; nothing extra to draw. */
  | { kind: "none" };

export interface PileFlight {
  from: AnchorKey;
  to: AnchorKey;
  /**
   * The cards seen making the trip; one flight is drawn for all of them.
   * Empty when only the piles' sizes showed it.
   */
  ids: ObjectId[];
}

export interface MotionPlan {
  /** False for jumps that shouldn't animate: a new game, a rewind, a skipped turn. */
  animate: boolean;
  /** Where a card that moved came from, used when its old element is gone. */
  origins: Map<ObjectId, Place>;
  /** Where a card that moved went, used when it has no element on the new board. */
  destinations: Map<ObjectId, Place>;
  /** Cards that went between piles and hidden zones, with no card on screen at either end. */
  pileFlights: PileFlight[];
  /** Cards each player drew into a hand shown as backs (the opponent's). */
  drawnBacks: Map<PlayerId, number>;
  /** Cards that moved between hidden piles of position ids, counted by the piles' sizes. */
  unseenMoves: number;
  /** Life change per player. */
  life: Map<PlayerId, number>;
  /** Permanents dealt damage. */
  hits: ObjectId[];
  /** Permanents whose power, toughness, loyalty or counters changed. */
  pulses: ObjectId[];
  /** Sources of abilities that just went on the stack. */
  sources: ObjectId[];
}

export interface PlanInput {
  prev: GameState | null;
  next: GameState;
  events: readonly GameEvent[];
  /** The player at this screen: their hand is drawn face up, card by card. */
  viewer: PlayerId;
}

const PILE_OF_ZONE: Partial<Record<Zone, PileZone>> = {
  Library: "library",
  Graveyard: "graveyard",
  Exile: "exile",
  Hand: "hand",
};

function anchorOf(zone: Zone, owner: PlayerId): AnchorKey | null {
  const pile = PILE_OF_ZONE[zone];
  return pile ? `${pile}:${owner}` : null;
}

/**
 * Zones drawn without one element per card: piles show their top card, a
 * library and the opponent's hand show backs. A move between two of these
 * has nothing on screen to animate except a flight between the anchors.
 */
function isElementless(zone: Zone, owner: PlayerId, viewer: PlayerId): boolean {
  switch (zone) {
    case "Library":
    case "Graveyard":
    case "Exile":
      return true;
    case "Hand":
      return owner !== viewer;
    case "Battlefield":
    case "Stack":
    case "Command":
      return false;
  }
}

/** Where a card was or went: its object, or the pile an event named for it. */
interface End {
  zone: Zone;
  owner: PlayerId;
}

/** Where a card was before, as a place to start from when its old element is gone. */
function placeOf(end: End | undefined): Place {
  if (!end) return { kind: "fade" };
  if (end.zone === "Battlefield" || end.zone === "Stack") return { kind: "none" };
  const anchor = anchorOf(end.zone, end.owner);
  return anchor ? { kind: "anchor", anchor } : { kind: "fade" };
}

/** The hidden piles whose sizes stand for the moves this screen isn't shown. */
const COUNTED_PILES: readonly Zone[] = ["Library", "Hand"];

/** Position ids per pile ("Library:1"), the only trace of the cards nobody here can identify. */
function slotCounts(state: GameState): Map<string, number> {
  const counts = new Map<string, number>();
  for (const obj of Object.values(state.objects)) {
    if (!obj || !isSlotId(obj.id) || !COUNTED_PILES.includes(obj.zone)) continue;
    const key = `${obj.zone}:${obj.owner}`;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return counts;
}

function countersDiffer(a: GameObject, b: GameObject): boolean {
  const keys = new Set([...Object.keys(a.counters ?? {}), ...Object.keys(b.counters ?? {})]);
  for (const key of keys) {
    const k = key as keyof GameObject["counters"];
    if ((a.counters?.[k] ?? 0) !== (b.counters?.[k] ?? 0)) return true;
  }
  return false;
}

function isJump(prev: GameState, next: GameState): boolean {
  if ((prev.game_number ?? 1) !== (next.game_number ?? 1)) return true;
  // A takeback or rewind goes back in time; a reconnect may skip ahead.
  if (next.turn_number < prev.turn_number) return true;
  if (next.turn_number > prev.turn_number + 1) return true;
  return false;
}

export function planMotion({ prev, next, events, viewer }: PlanInput): MotionPlan {
  const plan: MotionPlan = {
    animate: prev != null && !isJump(prev, next),
    origins: new Map(),
    destinations: new Map(),
    pileFlights: [],
    drawnBacks: new Map(),
    unseenMoves: 0,
    life: new Map(),
    hits: [],
    pulses: [],
    sources: [],
  };
  const hidesOthers = openingHidesOthers(next.waiting_for, viewer);
  if (!prev || !plan.animate) return plan;

  const tokenSource = new Map<ObjectId, ObjectId>();
  const hits = new Set<ObjectId>();
  // The first zone each card left and the last it reached in this update.
  const cameFrom = new Map<ObjectId, Zone>();
  const wentTo = new Map<ObjectId, Zone>();
  for (const event of events) {
    if (event.type === "TokenCreated") tokenSource.set(event.data.object_id, event.data.source_id);
    else if (event.type === "DamageDealt" && "Object" in event.data.target && event.data.amount > 0) {
      hits.add(event.data.target.Object);
    } else if (event.type === "ZoneChanged") {
      const { object_id: id, from, to } = event.data;
      if (from && !cameFrom.has(id)) cameFrom.set(id, from);
      wentTo.set(id, to);
    }
  }

  const flights = new Map<string, PileFlight>();
  const addFlight = (from: AnchorKey, to: AnchorKey, ids: ObjectId[]) => {
    const flightKey = `${from}>${to}`;
    const flight = flights.get(flightKey) ?? { from, to, ids: [] };
    flight.ids.push(...ids);
    flights.set(flightKey, flight);
  };
  // Position ids per pile, and how many cards each pile gained or lost in
  // ways the position ids don't show: a card seen by its own id coming out of
  // the position ids or going into them, or a card known by its id arriving or
  // leaving with no event to say from or to where.
  const prevSlots = slotCounts(prev);
  const nextSlots = slotCounts(next);
  const offSlots = new Map<string, number>();
  const bump = (end: End, by: number) => {
    const key = `${end.zone}:${end.owner}`;
    offSlots.set(key, (offSlots.get(key) ?? 0) + by);
  };
  // A card shown or hidden where it lies (a hand revealed, say) has no event:
  // it stays in its pile, whose position ids shrank or grew by it.
  const shownInPlace = (end: End) =>
    (prevSlots.get(`${end.zone}:${end.owner}`) ?? 0) > (nextSlots.get(`${end.zone}:${end.owner}`) ?? 0);
  const hiddenInPlace = (end: End) =>
    (nextSlots.get(`${end.zone}:${end.owner}`) ?? 0) > (prevSlots.get(`${end.zone}:${end.owner}`) ?? 0);
  const ids = new Set<string>([...Object.keys(prev.objects), ...Object.keys(next.objects)]);
  for (const key of ids) {
    const id = Number(key) as ObjectId;
    if (isSlotId(id)) continue;
    const before = prev.objects[key];
    const after = next.objects[key];

    if (before && after && before.zone === after.zone && (before.incarnation ?? 0) === (after.incarnation ?? 0)) {
      if (after.zone === "Battlefield") {
        const statsChanged = before.power !== after.power
          || before.toughness !== after.toughness
          || before.loyalty !== after.loyalty
          || countersDiffer(before, after);
        if (statsChanged) plan.pulses.push(id);
      }
      continue;
    }
    if (!before && !after) continue;

    // A card that left and came back to the same zone in one update (a blink)
    // stays where it is; mark it so the change isn't silent.
    if (before && after && before.zone === after.zone) {
      if (after.zone === "Battlefield") plan.pulses.push(id);
      continue;
    }

    // A card that came out of a pile of position ids has no object before
    // this update, and one that went into such a pile none after it: the
    // zone-change event names the pile.
    const was: End | undefined = before
      ?? (after && cameFrom.has(id) ? { zone: cameFrom.get(id)!, owner: after.owner } : undefined)
      ?? (after && !wentTo.has(id) && !tokenSource.has(id) && shownInPlace(after) ? after : undefined);
    const is: End | undefined = after
      ?? (before && wentTo.has(id) ? { zone: wentTo.get(id)!, owner: before.owner } : undefined)
      ?? (before && !cameFrom.has(id) && hiddenInPlace(before) ? before : undefined);
    if (!before && was) bump(was, 1);
    if (!after && is) bump(is, -1);
    if (!was && after && COUNTED_PILES.includes(after.zone)) bump(after, 1);
    if (!is && before && COUNTED_PILES.includes(before.zone)) bump(before, -1);
    if (was && is && was.zone === is.zone && was.owner === is.owner) continue;

    const source = tokenSource.get(id);
    const origin: Place = was ? placeOf(was) : source != null ? { kind: "object", id: source } : { kind: "fade" };
    const destination: Place = is ? placeOf(is) : { kind: "fade" };
    plan.origins.set(id, origin);
    plan.destinations.set(id, destination);

    // During the opening, another player's redraws and bottomed cards are not
    // shown to a viewer still deciding (openingConceal.ts).
    if (was && is && !(hidesOthers && is.owner !== viewer)) {
      const fromHidden = isElementless(was.zone, was.owner, viewer);
      const toHidden = isElementless(is.zone, is.owner, viewer);
      if (was.zone === "Library" && is.zone === "Hand" && is.owner !== viewer) {
        plan.drawnBacks.set(is.owner, (plan.drawnBacks.get(is.owner) ?? 0) + 1);
      } else if (fromHidden && toHidden) {
        const from = anchorOf(was.zone, was.owner);
        const to = anchorOf(is.zone, is.owner);
        if (from && to && from !== to) addFlight(from, to, [id]);
      }
    }
  }

  // The moves nobody here was shown: what each pile gained or lost beyond
  // the moves seen above. Cards that left a player's library while as many
  // joined their hand were drawn; cards that left the hand while as many
  // joined the library were put back.
  const unseen = (zone: Zone, owner: PlayerId) => {
    const key = `${zone}:${owner}`;
    return (nextSlots.get(key) ?? 0) - (prevSlots.get(key) ?? 0) + (offSlots.get(key) ?? 0);
  };
  for (const { id: owner } of next.players) {
    if (hidesOthers && owner !== viewer) continue;
    const hand = unseen("Hand", owner);
    const library = unseen("Library", owner);
    const drawn = Math.min(Math.max(hand, 0), Math.max(-library, 0));
    const putBack = Math.min(Math.max(-hand, 0), Math.max(library, 0));
    if (drawn > 0 && owner !== viewer) {
      plan.drawnBacks.set(owner, (plan.drawnBacks.get(owner) ?? 0) + drawn);
    }
    if (putBack > 0) addFlight(`hand:${owner}`, `library:${owner}`, []);
    plan.unseenMoves += drawn + putBack;
  }
  plan.pileFlights = [...flights.values()];

  for (const player of next.players) {
    const was = prev.players.find((p) => p.id === player.id);
    if (!was || player.has_no_life_total) continue;
    const delta = player.life - was.life;
    if (delta !== 0) plan.life.set(player.id, delta);
  }

  // Only permanents still on the battlefield flash; a creature that died in
  // the same update flashes on its way to the graveyard (the DOM layer
  // applies hits to departing cards too).
  plan.hits = [...hits];

  const before = new Set(prev.stack.map((entry) => entry.id));
  for (const entry of next.stack) {
    if (before.has(entry.id) || entry.kind.type === "Spell") continue;
    if (!plan.sources.includes(entry.source_id)) plan.sources.push(entry.source_id);
  }
  return plan;
}

/** Number of cards that changed zone: a large count means a jump, not a play. */
export function movedCount(plan: MotionPlan): number {
  return plan.origins.size + plan.unseenMoves;
}
