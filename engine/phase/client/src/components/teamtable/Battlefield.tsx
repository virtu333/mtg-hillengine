import { useMemo, useRef } from "react";

import type { GameObject, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { buildPlayerBattlefieldView } from "../../viewmodel/gameStateView.ts";
import { buildBoardInteractionState } from "../board/BoardInteractionContext.tsx";
import { clickObject } from "./objectClick.ts";
import { type CardMark, type CardSize, GhostSlot, TableCard, cardLayoutWidth } from "./TableCard.tsx";
import { useTableStore } from "./tableStore.ts";
import { useStackHighlights } from "./stackHighlights.ts";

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
  | { kind: "card"; obj: GameObject; count: number; memberIds: ObjectId[] }
  | { kind: "ghost"; obj: GameObject };

/**
 * Keeps an empty outline where a permanent stood when it leaves the
 * battlefield, until the turn ends, so the cards around it don't shift.
 * Presentation only: what left, and where, comes from the engine's state.
 */
function useGhostSlots(live: GameObject[], turnKey: string): Slot[] {
  const memory = useRef<{ turnKey: string; order: (ObjectId | { ghost: GameObject })[]; seen: Map<ObjectId, GameObject> }>({
    turnKey,
    order: [],
    seen: new Map(),
  });
  return useMemo(() => {
    const m = memory.current;
    if (m.turnKey !== turnKey) {
      m.turnKey = turnKey;
      m.order = m.order.filter((entry) => typeof entry === "number");
    }
    const liveIds = new Set(live.map((o) => o.id));
    const next: (ObjectId | { ghost: GameObject })[] = [];
    for (const entry of m.order) {
      if (typeof entry === "number") {
        if (liveIds.has(entry)) next.push(entry);
        else {
          const last = m.seen.get(entry);
          if (last) next.push({ ghost: last });
        }
      } else {
        next.push(entry);
      }
    }
    const placed = new Set(next.filter((e): e is ObjectId => typeof e === "number"));
    for (const obj of live) if (!placed.has(obj.id)) next.push(obj.id);
    m.order = next;
    for (const obj of live) m.seen.set(obj.id, obj);
    const byId = new Map(live.map((o) => [o.id, o]));
    return next.map((entry) =>
      typeof entry === "number"
        ? { kind: "card" as const, obj: byId.get(entry)!, count: 1, memberIds: [entry] }
        : { kind: "ghost" as const, obj: entry.ghost },
    );
  }, [live, turnKey]);
}

interface RowProps {
  slots: Slot[];
  size: CardSize;
  top: number;
  width: number;
  left: number;
  align: "flex-start" | "flex-end";
  marksFor: (ids: ObjectId[]) => { marks: CardMark[]; chip: string | null };
  /** Auras and Equipment tuck behind their host, peeking out on the side away from the centre. */
  attachmentsOf: (obj: GameObject) => GameObject[];
  peekDown: boolean;
}

const ATTACH_PEEK = 18;

function Row({ slots, size, top, width, left, align, marksFor, attachmentsOf, peekDown }: RowProps) {
  const widths = slots.map((s) => cardLayoutWidth(size, s.obj.tapped && s.kind === "card"));
  const gap = fittedGap(widths, width);
  return (
    <div className="tt-row" style={{ top, left, width, alignItems: align, ["--tt-gap" as string]: `${gap}px` }}>
      {slots.map((slot) => {
        if (slot.kind === "ghost") return <GhostSlot key={`g${slot.obj.id}`} obj={slot.obj} size={size} />;
        const { marks, chip } = marksFor(slot.memberIds);
        const attached = slot.count === 1 ? attachmentsOf(slot.obj) : [];
        const host = (
          <TableCard
            key={slot.memberIds[0]}
            obj={slot.obj}
            size={size}
            count={slot.count}
            marks={marks}
            chip={chip}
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
          <div key={slot.memberIds[0]} className="tt-host">
            {attached.map((att, i) => {
              const offset = (attached.length - i) * ATTACH_PEEK;
              const m = marksFor([att.id]);
              return (
                <TableCard
                  key={att.id}
                  obj={att}
                  size={size}
                  marks={m.marks}
                  chip={m.chip}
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
  const selectedAttackers = useUiStore((s) => s.selectedAttackers);
  const combatMode = useUiStore((s) => s.combatMode);
  const payIds = useTableStore((s) => s.payIds);
  const stackMarks = useStackHighlights().objects;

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

  const turnKey = `${gameState?.game_number ?? 1}:${gameState?.turn_number ?? 0}`;
  const nonlandSlots = useGhostSlots(nonlands, turnKey);

  const landSlots = useMemo<Slot[]>(() => {
    if (!gameState) return [];
    return view.lands
      .map((group) => {
        const members = group.ids.map((id) => gameState.objects[id]).filter((o): o is GameObject => o != null && o.attached_to == null);
        return members.length
          ? { kind: "card" as const, obj: members[0], count: members.length, memberIds: members.map((m) => m.id) }
          : null;
      })
      .filter((s): s is NonNullable<typeof s> => s != null);
  }, [gameState, view]);

  const board = useMemo(
    () => buildBoardInteractionState(gameState, waitingFor, legalActionsByObject, canAct, true),
    [gameState, waitingFor, legalActionsByObject, canAct],
  );

  const attacking = useMemo(
    () => new Set((gameState?.combat?.attackers ?? []).map((a) => a.object_id)),
    [gameState?.combat?.attackers],
  );

  const marksFor = (ids: ObjectId[]) => {
    const marks: CardMark[] = [];
    let chip: string | null = null;
    const any = (set: ReadonlySet<ObjectId>) => ids.some((id) => set.has(id));
    if (any(board.validTargetObjectIds) || any(board.boardChoiceObjectIds) || any(board.selectableManaCostCreatureIds)) {
      marks.push(ids.some((id) => selectedCardIds.includes(id)) ? "pick" : "tgt");
    } else if (combatMode === "attackers" && any(board.validAttackerIds)) {
      marks.push(ids.some((id) => selectedAttackers.includes(id)) ? "atk" : "can");
    } else if (any(attacking)) {
      marks.push("atk");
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
      <Row slots={nonlandSlots} size="md" top={tops.nonland} width={rowWidth} left={sideInset} align="flex-start" marksFor={marksFor} attachmentsOf={attachmentsOf} peekDown={!near} />
      <Row slots={landSlots} size="sm" top={tops.land} width={rowWidth} left={sideInset} align="flex-start" marksFor={marksFor} attachmentsOf={attachmentsOf} peekDown={!near} />
    </>
  );
}
