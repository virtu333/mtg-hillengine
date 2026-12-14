import type { GameEvent, GameObject, GameState, ObjectId, PlayerId, Zone } from "../../../adapter/types.ts";

/**
 * What one engine update should look like on the table. Presentation only:
 * it reads the public difference between two boards (zones, life, P/T,
 * counters, the stack) and never infers anything the engine didn't show.
 *
 * Hidden-information rule: a card entering or leaving a hidden zone (a
 * library, the opponent's hand) moves to or from that zone's anchor, the
 * middle of the pile or fan, never a particular slot. The opponent's hand
 * keeps stable object ids, so animating from the slot a card sat in would
 * show how long they had held it.
 */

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
  /** The cards that made the trip; one flight is drawn for all of them. */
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

/** Where a card was before, as a place to start from when its old element is gone. */
function placeOf(obj: GameObject | undefined): Place {
  if (!obj) return { kind: "fade" };
  if (obj.zone === "Battlefield" || obj.zone === "Stack") return { kind: "none" };
  const anchor = anchorOf(obj.zone, obj.owner);
  return anchor ? { kind: "anchor", anchor } : { kind: "fade" };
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
    life: new Map(),
    hits: [],
    pulses: [],
    sources: [],
  };
  if (!prev || !plan.animate) return plan;

  const tokenSource = new Map<ObjectId, ObjectId>();
  const hits = new Set<ObjectId>();
  for (const event of events) {
    if (event.type === "TokenCreated") tokenSource.set(event.data.object_id, event.data.source_id);
    else if (event.type === "DamageDealt" && "Object" in event.data.target && event.data.amount > 0) {
      hits.add(event.data.target.Object);
    }
  }

  const flights = new Map<string, PileFlight>();
  const ids = new Set<string>([...Object.keys(prev.objects), ...Object.keys(next.objects)]);
  for (const key of ids) {
    const id = Number(key) as ObjectId;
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

    const source = tokenSource.get(id);
    const origin: Place = before ? placeOf(before) : source != null ? { kind: "object", id: source } : { kind: "fade" };
    const destination: Place = after ? placeOf(after) : { kind: "fade" };
    plan.origins.set(id, origin);
    plan.destinations.set(id, destination);

    if (before && after) {
      const fromHidden = isElementless(before.zone, before.owner, viewer);
      const toHidden = isElementless(after.zone, after.owner, viewer);
      if (before.zone === "Library" && after.zone === "Hand" && after.owner !== viewer) {
        plan.drawnBacks.set(after.owner, (plan.drawnBacks.get(after.owner) ?? 0) + 1);
      } else if (fromHidden && toHidden) {
        const from = anchorOf(before.zone, before.owner);
        const to = anchorOf(after.zone, after.owner);
        if (from && to && from !== to) {
          const flightKey = `${from}>${to}`;
          const flight = flights.get(flightKey) ?? { from, to, ids: [] };
          flight.ids.push(id);
          flights.set(flightKey, flight);
        }
      }
    }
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
  return plan.origins.size;
}
