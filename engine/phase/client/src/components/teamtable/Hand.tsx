import { useCallback, useEffect, useMemo, useRef } from "react";

import type { GameObject, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { playFromHand, previewPayment } from "./handPlay.ts";
import { TableCard } from "./TableCard.tsx";
import { NO_IDS, useTableStore } from "./tableStore.ts";

const CARD_W = 130;
const OVERLAP = 34;

/** Your hand, fanned along the bottom edge. One click plays a playable card. */
export function Hand({ playerId, stageWidth, top }: { playerId: PlayerId; stageWidth: number; top: number }) {
  const hand = useGameStore((s) => s.gameState?.players[playerId]?.hand);
  const objects = useGameStore((s) => s.gameState?.objects);
  const legalActionsByObject = useGameStore((s) => s.legalActionsByObject);
  const priority = useGameStore((s) => s.waitingFor?.type === "Priority");
  // A card being cast (choosing targets, paying) waits on the stack side, not in hand.
  // The card being cast already shows on the stack while its targets, modes
  // or costs are chosen; hide it from the hand meanwhile.
  const pendingCast = useGameStore((s) => {
    const data = s.waitingFor && "data" in s.waitingFor ? (s.waitingFor.data as { pending_cast?: { object_id?: number } }) : null;
    return data?.pending_cast?.object_id ?? s.gameState?.pending_cast?.object_id ?? null;
  });
  const canAct = useCanActForWaitingState();
  const setPayIds = useTableStore((s) => s.setPayIds);
  const peek = useTableStore((s) => s.peek);
  const hoverSeq = useRef(0);

  const cards = useMemo(
    () => (hand ?? [])
      .filter((id) => id !== pendingCast)
      .map((id) => objects?.[id])
      .filter((o): o is GameObject => o != null),
    [hand, objects, pendingCast],
  );
  const playable = useMemo(
    () => new Set(priority && canAct ? Object.keys(legalActionsByObject).map(Number) : []),
    [priority, canAct, legalActionsByObject],
  );

  // A played card leaves without a mouseleave: drop its payment preview.
  useEffect(() => {
    hoverSeq.current += 1;
    setPayIds(NO_IDS);
  }, [hand, setPayIds]);

  const onHoverChange = useCallback(
    (id: ObjectId, hovering: boolean) => {
      const seq = ++hoverSeq.current;
      if (!hovering || !playable.has(id)) {
        setPayIds(NO_IDS);
        return;
      }
      void previewPayment(id).then((ids) => {
        if (seq !== hoverSeq.current || !ids || ids.length === 0) return;
        setPayIds(new Set(ids));
        const state = useGameStore.getState().gameState;
        const name = (i: ObjectId) => state?.objects[i]?.name ?? "";
        const open = (state?.battlefield ?? [])
          .map((i) => state?.objects[i])
          .filter((o): o is GameObject =>
            o != null
            && o.controller === playerId
            && !o.tapped
            && o.card_types.core_types.includes("Land")
            && !ids.includes(o.id))
          .map((o) => o.name);
        const card = state?.objects[id];
        if (useTableStore.getState().peekId === id && card) {
          peek(id, [
            `Auto-pay taps ${listNames(ids.map(name))}.`,
            open.length ? `Leaves ${listNames(open)} open.` : "Leaves nothing open.",
          ]);
        }
      });
    },
    [playable, setPayIds, peek, playerId],
  );

  // Overlap more when the hand is wide, so it never runs under the side columns.
  const available = stageWidth - 600;
  const natural = cards.length * (CARD_W - OVERLAP) + OVERLAP;
  const overlap = natural > available && cards.length > 1
    ? Math.min(CARD_W * 0.8, CARD_W - (available - CARD_W) / (cards.length - 1))
    : OVERLAP;

  return (
    <div
      className="tt-hand"
      data-motion-anchor={`hand:${playerId}`}
      style={{ top, paddingRight: overlap, ["--tt-hand-overlap" as string]: `${-overlap}px` }}
    >
      {cards.map((obj) => (
        <TableCard
          key={obj.id}
          obj={obj}
          size="hd"
          faceSize="normal"
          bare
          marks={playable.has(obj.id) ? ["can"] : []}
          onHoverChange={onHoverChange}
          onClick={(id) => {
            if (playFromHand(id)) setPayIds(NO_IDS);
          }}
        />
      ))}
    </div>
  );
}

/** "A", "A and B", "A, B and C". */
export function listNames(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The opponent's hand: card backs peeking in from the top edge. */
export function OpponentHand({ playerId, count }: { playerId: PlayerId; count: number }) {
  // Backs are keyed by position, never by card: which card left their hand is not ours to see.
  return (
    <div
      data-motion-anchor={`hand:${playerId}`}
      style={{ position: "absolute", top: -64, left: 0, right: 0, display: "flex", justifyContent: "center", paddingRight: 44 }}
    >
      {Array.from({ length: count }, (_, i) => (
        <div key={i} className="tt-back" data-motion-key={`back:${playerId}:${i}`} style={{ marginRight: -44 }} />
      ))}
    </div>
  );
}
