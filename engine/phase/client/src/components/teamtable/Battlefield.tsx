import { useMemo, useRef } from "react";

import type { GameObject, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { buildPlayerBattlefieldView } from "../../viewmodel/gameStateView.ts";
import { buildBoardInteractionState } from "../board/BoardInteractionContext.tsx";
import { useCombatMarks } from "./Combat.tsx";
import { clickObject } from "./objectClick.ts";
import { type CardMark, type CardSize, GhostSlot, TableCard, cardLayoutWidth } from "./TableCard.tsx";
import { useTableStore } from "./tableStore.ts";
import { useStackHighlights, useStackObjectIds } from "./stackHighlights.ts";
import { type ObjectMarks, marksSignature, useObjectMarks } from "./objectMarks.ts";
import { LOOK } from "./look.ts";
import { BACK_TOP, FRONT_BOTTOM, FRONT_TOP, LAND_TOP, Thumb, useTargetArt } from "./proto/Proto.tsx";
import { pileFanWidth } from "./cardStates.ts";
import { type Placed, useMovedAt } from "./settle.ts";

const GAP = 10;

/** Gap between cards so a row fits its width; overlaps (negative) when crowded. */
function fittedGap(widths: number[], available: number): number {
  if (widths.length < 2) return GAP;
  const total = widths.reduce((a, b) => a + b, 0);
  const natural = total + GAP * (widths.length - 1);
  if (natural <= available) return GAP;
  const smallest = Math.min(...widths);
  return Math.max((available - total) / (widths.length - 1), -smallest * 0.72);
}

type Slot =
  | { kind: "card"; obj: GameObject; count: number; memberIds: ObjectId[]; sig?: string }
  | { kind: "ghost"; obj: GameObject };

/**
 * Keeps an empty outline where a permanent stood when it leaves the
 * battlefield, until the turn ends, so the cards around it don't shift.
 * A permanent that only left the row (it became attached, or a land) leaves
 * no outline; one that comes back with the same id takes its old spot.
 * Presentation only: what left, and where, comes from the engine's state.
 */
export function placeGhostSlots(
  memory: GhostMemory,
  live: readonly GameObject[],
  onBattlefield: ReadonlySet<ObjectId>,
  turnKey: string,
  gameKey = "",
): Slot[] {
  const m = memory;
  if ((m.gameKey ?? "") !== gameKey) {
    // A new game (the next game of a match, or Play again) starts with an
    // empty board: nothing from the last game leaves an outline.
    m.gameKey = gameKey;
    m.turnKey = turnKey;
    m.order = [];
    m.seen.clear();
  } else if (m.turnKey !== turnKey) {
    m.turnKey = turnKey;
    m.order = m.order.filter((entry) => typeof entry === "number");
  }
  const liveIds = new Set(live.map((o) => o.id));
  const next: (ObjectId | { ghost: GameObject })[] = [];
  for (const entry of m.order) {
    if (typeof entry === "number") {
      if (liveIds.has(entry)) next.push(entry);
      else if (!onBattlefield.has(entry)) {
        // A token that leaves stops existing (CR 111.7): no outline for it.
        const last = m.seen.get(entry);
        if (last && !last.is_token) next.push({ ghost: last });
      }
    } else if (liveIds.has(entry.ghost.id)) {
      // Back on the battlefield this turn: into its own spot.
      next.push(entry.ghost.id);
    } else {
      next.push(entry);
    }
  }
  const placed = new Set(next.filter((e): e is ObjectId => typeof e === "number"));
  for (const obj of live) {
    if (!placed.has(obj.id)) {
      next.push(obj.id);
      placed.add(obj.id);
    }
  }
  m.order = next;
  for (const obj of live) m.seen.set(obj.id, obj);
  const byId = new Map(live.map((o) => [o.id, o]));
  return next.map((entry) =>
    typeof entry === "number"
      ? { kind: "card" as const, obj: byId.get(entry)!, count: 1, memberIds: [entry] }
      : { kind: "ghost" as const, obj: entry.ghost },
  );
}

export interface GhostMemory {
  /** The game the outlines belong to; a new one clears them all. */
  gameKey?: string;
  turnKey: string;
  order: (ObjectId | { ghost: GameObject })[];
  seen: Map<ObjectId, GameObject>;
}

function useGhostSlots(live: GameObject[], onBattlefield: ReadonlySet<ObjectId>, turnKey: string, gameKey: string): Slot[] {
  const memory = useRef<GhostMemory>({ gameKey, turnKey, order: [], seen: new Map() });
  return useMemo(
    () => placeGhostSlots(memory.current, live, onBattlefield, turnKey, gameKey),
    [live, onBattlefield, turnKey, gameKey],
  );
}

/**
 * Land piles in the order the player expects to click them: grouped by name
 * in the order the names arrived, untapped before tapped. Tapping a land from
 * a pile leaves the untapped pile where it was, so the next click on the same
 * spot taps the next land instead of untapping the one just tapped.
 */
export function orderLandPiles<T extends { name: string; tapped: boolean }>(piles: readonly T[]): T[] {
  const firstSeen = new Map<string, number>();
  piles.forEach((p, i) => {
    if (!firstSeen.has(p.name)) firstSeen.set(p.name, i);
  });
  return piles
    .map((p, i) => ({ p, i }))
    .sort((a, b) =>
      (firstSeen.get(a.p.name)! - firstSeen.get(b.p.name)!)
      || (Number(a.p.tapped) - Number(b.p.tapped))
      || (a.i - b.i))
    .map(({ p }) => p);
}

/** The predefined resource tokens of CR 111.10 that tables keep in a pile. */
const RESOURCE_TOKEN_TYPES = new Set([
  "Treasure", "Food", "Gold", "Clue", "Blood", "Powerstone", "Map", "Junk", "Shard", "Incubator", "Lander", "Mutagen",
]);

/**
 * Tokens that are only resources (Map, Treasure, Clue, Food): noncreature
 * tokens with one of the predefined resource subtypes (CR 111.10), not
 * attached to anything and with nothing attached to them. They sit in piles
 * at the end of the lands row, out of the way of the creatures, one pile per
 * kind. Any other token (a copy of The One Ring, a Role, a big artifact
 * token) stays with the other permanents.
 */
export function isPiledToken(obj: GameObject): boolean {
  const types = obj.card_types.core_types;
  return obj.is_token === true
    && obj.card_types.subtypes.some((t) => RESOURCE_TOKEN_TYPES.has(t))
    && obj.attached_to == null
    && (obj.attachments?.length ?? 0) === 0
    && !types.includes("Creature")
    && !types.includes("Land")
    && !types.includes("Planeswalker")
    && !types.includes("Battle");
}

/** The counters a card shows, as a key: the same source its chips are drawn from. */
export function countersKey(obj: GameObject): string {
  return Object.entries(obj.counters ?? {})
    .filter(([, n]) => (n ?? 0) > 0)
    .map(([type, n]) => `${type}:${n}`)
    .sort()
    .join(",");
}

/**
 * Piles of identical resource tokens. Two tokens share a pile when they read
 * the same, are both tapped or both untapped, carry the same counters and the
 * same lasting marks; a different printing of the same token doesn't split it.
 */
export function tokenPiles(
  tokens: readonly GameObject[],
  markSignature: (id: ObjectId) => string,
): { obj: GameObject; memberIds: ObjectId[]; sig: string }[] {
  const piles = new Map<string, GameObject[]>();
  // Anything that tells two of them apart on the table keeps them apart.
  const sigOf = (token: GameObject) => [
    token.token_rules_text ?? "",
    countersKey(token),
    JSON.stringify(token.keywords ?? []),
    [...(token.color ?? [])].sort().join(""),
    token.phase_status?.status ?? "PhasedIn",
    markSignature(token.id),
  ].join("|");
  for (const token of tokens) {
    const key = `${token.name}|${token.tapped ? 1 : 0}|${sigOf(token)}`;
    piles.set(key, [...(piles.get(key) ?? []), token]);
  }
  return [...piles.values()].map((members) => ({
    obj: members[0],
    memberIds: members.map((m) => m.id),
    sig: sigOf(members[0]),
  }));
}

type CardSlot = Extract<Slot, { kind: "card" }>;

/**
 * A pile stands for interchangeable cards. When the game singles one out (a
 * prompt asks for a choice among them, a card is picked, a spell or ability
 * on the stack points at one, something is attached to one) the pile opens
 * into its cards, so each click and each mark lands on the card it means.
 */
export function openPilesWhereIdentityMatters(slots: readonly CardSlot[], singledOut: ReadonlySet<ObjectId>, objects: Record<string, GameObject | undefined>): CardSlot[] {
  return slots.flatMap((slot) => {
    if (slot.count < 2) return [slot];
    const opens = slot.memberIds.some((id) => singledOut.has(id) || (objects[id]?.attachments?.length ?? 0) > 0);
    if (!opens) return [slot];
    return slot.memberIds.flatMap((id) => {
      const obj = objects[id];
      return obj ? [{ kind: "card" as const, obj, count: 1, memberIds: [id] }] : [];
    });
  });
}

/** What a click on a slot aims at: one card, or a pile by name and tapped state. */
function aimKey(slot: Slot): string {
  if (slot.kind === "card" && slot.count > 1) return `pile:${slot.obj.name}:${slot.sig ?? ""}:${slot.obj.tapped ? 1 : 0}`;
  return `id:${slot.obj.id}`;
}

interface RowProps {
  slots: Slot[];
  size: CardSize;
  top: number;
  width: number;
  left: number;
  align: "flex-start" | "flex-end";
  marksFor: (ids: ObjectId[]) => { marks: CardMark[]; chip: string | null; paying: number };
  /** Lasting marks; a pile's members share them (piles split where they differ). */
  objectMarks: (id: ObjectId) => ObjectMarks;
  /** Auras and Equipment tuck behind their host, peeking out on the side away from the centre. */
  attachmentsOf: (obj: GameObject) => GameObject[];
  peekDown: boolean;
  /** Prototype: tiles as wide as the row allows, between these. */
  tile?: { min: number; max: number };
  front?: "near" | "far";
  /** Slots after this index start a new group. */
  breakAt?: number;
}

const GROUP_GAP = 26;
const TILE_H = LOOK.has("tile") ? 0.88 : LOOK.has("full") ? 1.395 : 0.79;

const ATTACH_PEEK = 18;
/** Highest z-index a crowded row gives a card: under the hover preview (30) and the hovered card (33). */
const CROWDED_LAYER_CAP = 29;

function Row({ slots, size, top, width, left, align, marksFor, objectMarks, attachmentsOf, peekDown, tile, front, breakAt = -1 }: RowProps) {
  const targetArt = useTargetArt();
  const widths = slots.map((s) => (s.kind === "card" ? cardLayoutWidth(size, s.obj.tapped, s.count) : cardLayoutWidth(size, false)));
  let tw = 0;
  let gap = fittedGap(widths, width);
  const broken = tile != null && breakAt > 0 && breakAt < slots.length;
  if (tile) {
    const fans = slots.reduce((a, s) => a + (s.kind === "card" ? pileFanWidth(s.count) : 0), 0);
    const room = width - (broken ? GROUP_GAP : 0);
    tw = Math.floor(Math.min(tile.max, Math.max(tile.min, (room - fans - 8 * (slots.length - 1)) / Math.max(1, slots.length))));
    slots.forEach((s, i) => { widths[i] = tw + (s.kind === "card" ? pileFanWidth(s.count) : 0); });
    gap = Math.min(12, fittedGap(widths, room));
  }
  const placed: Placed[] = [];
  let x = 0;
  slots.forEach((slot, i) => {
    placed.push({ key: aimKey(slot), x });
    x += widths[i] + gap;
  });
  const movedAt = useMovedAt(placed);
  // Overlapping cards stack left over right, so each card's right edge (P/T,
  // counters) shows from under its neighbour. Capped below the hover preview
  // (.tt-peek, 30) and the hovered card (33), which stays under prompts
  // (.tt-scrim, 34).
  const layer = (i: number): React.CSSProperties | undefined =>
    (gap < 0 ? { zIndex: Math.min(slots.length - i, CROWDED_LAYER_CAP) } : undefined);
  return (
    <div className={gap < 0 ? "tt-row tt-crowd" : "tt-row"} data-front={front} data-break={broken ? "" : undefined} style={{ ...(tile ? { ["--tw" as string]: `${tw}px`, ["--th" as string]: `${Math.round(tw * TILE_H)}px` } : {}), top: front === "near" ? top - Math.round(tw * TILE_H) : top, left, width, alignItems: align, ["--tt-gap" as string]: `${gap}px` }}>
      {slots.map((slot, i) => {
        if (slot.kind === "ghost") return <GhostSlot key={`g${slot.obj.id}`} obj={slot.obj} size={size} />;
        const { marks, chip, paying } = marksFor(slot.memberIds);
        const lasting = objectMarks(slot.memberIds[0]);
        const attached = slot.count === 1 ? attachmentsOf(slot.obj) : [];
        const host = (
          <TableCard
            key={slot.memberIds[0]}
            obj={slot.obj}
            size={size}
            count={slot.count}
            members={slot.memberIds}
            marks={marks}
            chip={chip}
            tags={lasting.tags}
            look={lasting.look}
            paying={paying}
            note={lasting.notes}
            movedAt={movedAt.get(aimKey(slot))}
            faceSize={tile ? "normal" : undefined}
            tile={tile != null && LOOK.has("tile")}
            badge={LOOK.has("stack") && slot.count === 1 && targetArt.get(slot.obj.id)?.slice(0, 3).map((o, k) => <Thumb key={k} obj={o} className={`tt-tb tt-tb${k}`} />)}
            style={attached.length === 0 ? { ...layer(i), ...(broken && i === breakAt ? { marginLeft: gap + GROUP_GAP } : {}) } : undefined}
            repeatable={slot.count > 1}
            onClick={() => {
              // A pile acts through the first member the prompt accepts.
              const store = useGameStore.getState();
              const board = buildBoardInteractionState(store.gameState, store.waitingFor, store.legalActionsByObject, true, true);
              const actionable = slot.memberIds.find(
                (id) =>
                  board.validTargetObjectIds.has(id)
                  || board.boardChoiceObjectIds.has(id)
                  || board.activatableObjectIds.has(id)
                  || board.manaTappableObjectIds.has(id)
                  || board.undoableTapObjectIds.has(id),
              );
              clickObject(actionable ?? slot.memberIds[0]);
            }}
          />
        );
        if (attached.length === 0) return host;
        return (
          <div key={slot.memberIds[0]} className="tt-host" style={{ ...layer(i), ...(broken && i === breakAt ? { marginLeft: gap + GROUP_GAP } : {}) }}>
            {attached.map((att, i) => {
              const offset = (attached.length - i) * ATTACH_PEEK;
              const m = marksFor([att.id]);
              const attLasting = objectMarks(att.id);
              return (
                <TableCard
                  key={att.id}
                  obj={att}
                  size={size}
                  tile={tile != null && LOOK.has("tile")}
                  faceSize={tile ? "normal" : undefined}
                  marks={m.marks}
                  chip={m.chip}
                  tags={attLasting.tags}
                  look={attLasting.look}
                  note={attLasting.notes}
                  movedAt={movedAt.get(aimKey(slot))}
                  style={{ position: "absolute", left: 0, top: peekDown ? offset : -offset, zIndex: 0 }}
                  onClick={() => clickObject(att.id)}
                />
              );
            })}
            {host}
          </div>
        );
      })}
    </div>
  );
}

interface BattlefieldSideProps {
  playerId: PlayerId;
  /** The bottom (your) side: lands below creatures, rows grow downward. */
  near: boolean;
  stageWidth: number;
  sideInset: number;
}

/** One player's permanents: nonland permanents and lands, in two rows. */
export function BattlefieldSide({ playerId, near, stageWidth, sideInset }: BattlefieldSideProps) {
  const gameState = useGameStore((s) => s.gameState);
  const waitingFor = useGameStore((s) => s.waitingFor);
  const legalActionsByObject = useGameStore((s) => s.legalActionsByObject);
  const canAct = useCanActForWaitingState();
  const showOwnerPrintings = usePreferencesStore((s) => s.showOwnerPrintings);
  const selectedCardIds = useUiStore((s) => s.selectedCardIds);
  const combatMarks = useCombatMarks();
  const payIds = useTableStore((s) => s.payIds);
  const stackMarks = useStackHighlights().objects;
  const stackObjectIds = useStackObjectIds();
  const objectMarks = useObjectMarks();

  const view = useMemo(
    () => buildPlayerBattlefieldView(gameState, playerId, showOwnerPrintings),
    [gameState, playerId, showOwnerPrintings],
  );

  const nonlands = useMemo(() => {
    if (!gameState) return [];
    const ids = new Set<ObjectId>();
    for (const group of [...view.creatures, ...view.planeswalkers, ...view.other, ...view.support]) {
      for (const id of group.ids) ids.add(id);
    }
    // Battlefield order is entry order, so a card keeps its place.
    return gameState.battlefield
      .filter((id) => ids.has(id))
      .map((id) => gameState.objects[id])
      .filter((o): o is GameObject => o != null && o.attached_to == null && !isPiledToken(o));
  }, [gameState, view]);

  const gameId = useGameStore((s) => s.gameId);
  // The game whose board this is. Between games the engine already counts the
  // next game while the last one's permanents are still on the board, so a
  // key from game_number alone filed them under the new game, and the new
  // game's empty board left an outline for each.
  const gameOnBoard = (gameState?.game_number ?? 1) - (gameState?.match_phase === "BetweenGames" ? 1 : 0);
  const gameKey = `${gameId ?? ""}:${gameOnBoard}`;
  const turnKey = `${gameKey}:${gameState?.turn_number ?? 0}`;
  const battlefieldIds = useMemo(() => new Set<ObjectId>(gameState?.battlefield ?? []), [gameState?.battlefield]);
  const nonlandSlots = useGhostSlots(nonlands, battlefieldIds, turnKey, gameKey);

  const board = useMemo(
    () => buildBoardInteractionState(gameState, waitingFor, legalActionsByObject, canAct, true),
    [gameState, waitingFor, legalActionsByObject, canAct],
  );

  // Cards the game is singling out right now: piles holding one open up.
  const singledOut = useMemo(() => {
    const ids = new Set<ObjectId>([
      ...board.validTargetObjectIds,
      ...board.boardChoiceObjectIds,
      ...board.selectableManaCostCreatureIds,
      ...selectedCardIds,
      ...stackMarks.keys(),
      ...stackObjectIds,
    ]);
    return ids;
  }, [board, selectedCardIds, stackMarks, stackObjectIds]);

  const landSlots = useMemo<Slot[]>(() => {
    if (!gameState) return [];
    const pileSignature = (id: ObjectId) => marksSignature(objectMarks(id));
    const piles = view.lands
      .flatMap((group) => {
        const members = group.ids.map((id) => gameState.objects[id]).filter((o): o is GameObject => o != null && o.attached_to == null);
        // Cards that differ in a lasting mark (a chosen land type, a pending
        // trigger) are not the same card: each mark gets its own pile.
        const bySignature = new Map<string, GameObject[]>();
        for (const member of members) {
          const signature = pileSignature(member.id);
          bySignature.set(signature, [...(bySignature.get(signature) ?? []), member]);
        }
        return [...bySignature.entries()].map(([sig, pile]) => ({
          kind: "card" as const,
          obj: pile[0],
          count: pile.length,
          memberIds: pile.map((m) => m.id),
          sig,
        }));
      })
      .map((slot) => ({ slot, name: slot.obj.name, tapped: slot.obj.tapped }));
    // Map, Treasure, Clue and the like: piled after the lands, ×N.
    const tokens = gameState.battlefield
      .map((id) => gameState.objects[id])
      .filter((o): o is GameObject => o != null && o.controller === playerId && isPiledToken(o));
    const tokenSlots = tokenPiles(tokens, pileSignature).map((pile) => ({
      slot: { kind: "card" as const, obj: pile.obj, count: pile.memberIds.length, memberIds: pile.memberIds, sig: pile.sig },
      name: pile.obj.name,
      tapped: pile.obj.tapped,
    }));
    const ordered = [...orderLandPiles(piles), ...orderLandPiles(tokenSlots)].map(({ slot }) => slot);
    return openPilesWhereIdentityMatters(ordered, singledOut, gameState.objects);
  }, [gameState, view, objectMarks, playerId, singledOut]);

  const marksFor = (ids: ObjectId[]) => {
    const marks: CardMark[] = [];
    let chip: string | null = null;
    const any = (set: ReadonlySet<ObjectId>) => ids.some((id) => set.has(id));
    const targeted = any(board.validTargetObjectIds) || any(board.boardChoiceObjectIds) || any(board.selectableManaCostCreatureIds);
    if (targeted) marks.push(ids.some((id) => selectedCardIds.includes(id)) ? "pick" : "tgt");
    for (const id of ids) {
      const c = combatMarks(id, near);
      for (const m of c.marks) if (!(targeted && (m === "can" || m === "tgt")) && !marks.includes(m)) marks.push(m);
      chip = chip ?? c.chip;
    }
    // A payment lifts the cards it will tap. When it taps only some of a
    // pile, those copies lift out of the pile; the pile keeps its place.
    const paying = ids.filter((id) => payIds.has(id)).length;
    if (paying > 0 && paying === ids.length) marks.push("pay");
    for (const id of ids) {
      const s = stackMarks.get(id);
      if (s) {
        if (!marks.includes("tgt") && !marks.includes("pick")) marks.push(s.kind === "source" ? "src" : "tgt");
        chip = chip ?? s.chip;
      }
    }
    return { marks, chip, paying: paying < ids.length ? paying : 0 };
  };

  const attachmentsOf = (obj: GameObject): GameObject[] =>
    (obj.attachments ?? [])
      .map((id) => gameState?.objects[id])
      .filter((o): o is GameObject => o != null);

  const rowWidth = Math.max(300, stageWidth - sideInset * 2);
  const tops = near ? { nonland: 410, land: 562 } : { nonland: 190, land: 66 };
  if (LOOK.has("board")) {
    const inFront = (o: GameObject) => o.card_types.core_types.some((t) => t === "Creature" || t === "Planeswalker" || t === "Battle") || o.card_types.subtypes.includes("Vehicle");
    const frontSlots = nonlandSlots.filter((s) => inFront(s.obj));
    const others = nonlandSlots.filter((s) => !inFront(s.obj));
    const shared = { width: rowWidth, left: sideInset, align: "flex-start" as const, objectMarks, attachmentsOf, peekDown: !near };
    const strip = (ids: ObjectId[]) => {
      const m = marksFor(ids);
      // Position says who fights whom; a spell's art says what targets it.
      const keep = m.chip && /Needs|Must|Can't/.test(m.chip) ? m.chip.replace(/^.*· /, "") : m.chip && /^Attacking (?!you)/.test(m.chip) ? m.chip.replace("Attacking", "to") : null;
      return { ...m, chip: keep };
    };
    return (
      <>
        <Row {...shared} marksFor={strip} slots={frontSlots} size="md" top={near ? FRONT_BOTTOM : LOOK.has("full") ? 162 : FRONT_TOP} tile={LOOK.has("full") ? { min: 92, max: 126 } : { min: 92, max: LOOK.has("tile") ? 146 : 150 }} front={near ? "near" : "far"} />
        <Row {...shared} marksFor={strip} slots={[...landSlots, ...others]} breakAt={landSlots.length} size="sm" top={near ? LAND_TOP : BACK_TOP} tile={LOOK.has("full") ? { min: 72, max: 78 } : { min: 80, max: 106 }} />
      </>
    );
  }
  return (
    <>
      <Row slots={nonlandSlots} size="md" top={tops.nonland} width={rowWidth} left={sideInset} align="flex-start" marksFor={marksFor} objectMarks={objectMarks} attachmentsOf={attachmentsOf} peekDown={!near} />
      <Row slots={landSlots} size="sm" top={tops.land} width={rowWidth} left={sideInset} align="flex-start" marksFor={marksFor} objectMarks={objectMarks} attachmentsOf={attachmentsOf} peekDown={!near} />
    </>
  );
}
