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
import { useStackHighlights } from "./stackHighlights.ts";
import { type ObjectMarks, marksSignature, useObjectMarks } from "./objectMarks.ts";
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
 * A new game (another game number, or the turn count starting over) starts
 * from an empty row, so nothing from the last game is outlined.
 * Presentation only: what left, and where, comes from the engine's state.
 */
export function placeGhostSlots(
  memory: GhostMemory,
  live: readonly GameObject[],
  onBattlefield: ReadonlySet<ObjectId>,
  game: number,
  turn: number,
): Slot[] {
  const m = memory;
  const liveIds = new Set(live.map((o) => o.id));
  if (m.game !== game || turn < m.turn) {
    m.order = [];
    m.seen = new Map();
  } else if (m.turn !== turn) {
    // Outlines last until the turn ends, including for a permanent that left
    // in the same update the turn changed in.
    m.order = m.order.filter((entry) => typeof entry === "number" && liveIds.has(entry));
  }
  m.game = game;
  m.turn = turn;
  const next: (ObjectId | { ghost: GameObject })[] = [];
  for (const entry of m.order) {
    if (typeof entry === "number") {
      if (liveIds.has(entry)) next.push(entry);
      else if (!onBattlefield.has(entry)) {
        const last = m.seen.get(entry);
        if (last) next.push({ ghost: last });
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
  game: number;
  turn: number;
  order: (ObjectId | { ghost: GameObject })[];
  seen: Map<ObjectId, GameObject>;
}

/**
 * The outline memory lives in a ref and is updated while rendering. That is
 * safe to repeat: a second call with the same inputs returns the same slots
 * (StrictMode renders twice in development).
 */
function useGhostSlots(live: GameObject[], onBattlefield: ReadonlySet<ObjectId>, game: number, turn: number): Slot[] {
  const memory = useRef<GhostMemory>({ game, turn, order: [], seen: new Map() });
  return useMemo(
    () => placeGhostSlots(memory.current, live, onBattlefield, game, turn),
    [live, onBattlefield, game, turn],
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
  marksFor: (ids: ObjectId[]) => { marks: CardMark[]; chip: string | null };
  /** Lasting marks; a pile's members share them (piles split where they differ). */
  objectMarks: (id: ObjectId) => ObjectMarks;
  /** Auras and Equipment tuck behind their host, peeking out on the side away from the centre. */
  attachmentsOf: (obj: GameObject) => GameObject[];
  peekDown: boolean;
}

const ATTACH_PEEK = 18;

function Row({ slots, size, top, width, left, align, marksFor, objectMarks, attachmentsOf, peekDown }: RowProps) {
  const widths = slots.map((s) => cardLayoutWidth(size, s.obj.tapped && s.kind === "card"));
  const gap = fittedGap(widths, width);
  const placed: Placed[] = [];
  let x = 0;
  slots.forEach((slot, i) => {
    placed.push({ key: aimKey(slot), x });
    x += widths[i] + gap;
  });
  const movedAt = useMovedAt(placed);
  // Overlapping cards stack left over right, so each card's right edge (P/T,
  // counters) shows from under its neighbour.
  const layer = (i: number): React.CSSProperties | undefined => (gap < 0 ? { zIndex: slots.length - i } : undefined);
  return (
    <div className={gap < 0 ? "tt-row tt-crowd" : "tt-row"} style={{ top, left, width, alignItems: align, ["--tt-gap" as string]: `${gap}px` }}>
      {slots.map((slot, i) => {
        if (slot.kind === "ghost") return <GhostSlot key={`g${slot.obj.id}`} obj={slot.obj} size={size} />;
        const { marks, chip } = marksFor(slot.memberIds);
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
            note={lasting.notes}
            movedAt={movedAt.get(aimKey(slot))}
            style={attached.length === 0 ? layer(i) : undefined}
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
          <div key={slot.memberIds[0]} className="tt-host" style={layer(i)}>
            {attached.map((att, i) => {
              const offset = (attached.length - i) * ATTACH_PEEK;
              const m = marksFor([att.id]);
              const attLasting = objectMarks(att.id);
              return (
                <TableCard
                  key={att.id}
                  obj={att}
                  size={size}
                  marks={m.marks}
                  chip={m.chip}
                  tags={attLasting.tags}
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
      .filter((o): o is GameObject => o != null && o.attached_to == null);
  }, [gameState, view]);

  const gameNumber = gameState?.game_number ?? 1;
  const turnNumber = gameState?.turn_number ?? 0;
  const battlefieldIds = useMemo(() => new Set<ObjectId>(gameState?.battlefield ?? []), [gameState?.battlefield]);
  const nonlandSlots = useGhostSlots(nonlands, battlefieldIds, gameNumber, turnNumber);

  const landSlots = useMemo<Slot[]>(() => {
    if (!gameState) return [];
    const piles = view.lands
      .flatMap((group) => {
        const members = group.ids.map((id) => gameState.objects[id]).filter((o): o is GameObject => o != null && o.attached_to == null);
        // Cards that differ in a lasting mark (a chosen land type, a pending
        // trigger) are not the same card: each mark gets its own pile.
        const bySignature = new Map<string, GameObject[]>();
        for (const member of members) {
          const signature = marksSignature(objectMarks(member.id));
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
    return orderLandPiles(piles).map(({ slot }) => slot);
  }, [gameState, view, objectMarks]);

  const board = useMemo(
    () => buildBoardInteractionState(gameState, waitingFor, legalActionsByObject, canAct, true),
    [gameState, waitingFor, legalActionsByObject, canAct],
  );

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
    if (any(payIds)) marks.push("pay");
    for (const id of ids) {
      const s = stackMarks.get(id);
      if (s) {
        if (!marks.includes("tgt") && !marks.includes("pick")) marks.push(s.kind === "source" ? "src" : "tgt");
        chip = chip ?? s.chip;
      }
    }
    return { marks, chip };
  };

  const attachmentsOf = (obj: GameObject): GameObject[] =>
    (obj.attachments ?? [])
      .map((id) => gameState?.objects[id])
      .filter((o): o is GameObject => o != null);

  const rowWidth = Math.max(300, stageWidth - sideInset * 2);
  const tops = near ? { nonland: 410, land: 562 } : { nonland: 190, land: 66 };
  return (
    <>
      <Row slots={nonlandSlots} size="md" top={tops.nonland} width={rowWidth} left={sideInset} align="flex-start" marksFor={marksFor} objectMarks={objectMarks} attachmentsOf={attachmentsOf} peekDown={!near} />
      <Row slots={landSlots} size="sm" top={tops.land} width={rowWidth} left={sideInset} align="flex-start" marksFor={marksFor} objectMarks={objectMarks} attachmentsOf={attachmentsOf} peekDown={!near} />
    </>
  );
}
