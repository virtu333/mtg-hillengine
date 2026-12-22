import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { GameObject, ManaCost, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useAssist } from "../../config/assist.ts";
import { useCastableZoneObjects } from "../../hooks/useCastableZoneObjects.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { knownCardsToDraw, knownPileCards } from "../../viewmodel/knownCards.ts";
import { changedCost, costNote } from "./cardNotes.ts";
import { playLabel, playLiftedCard, previewPayment } from "./handPlay.ts";
import { CardFace } from "./CardFace.tsx";
import { frameOf } from "./PermanentFace.tsx";
import { TableCard } from "./TableCard.tsx";
import { type Placed, useMovedAt } from "./settle.ts";
import { NO_IDS, priorityWindowKey, useTableStore } from "./tableStore.ts";
import { cancelPassPress } from "./passPress.ts";

const CARD_W = 130;
const OVERLAP = 34;
/** Space between the hand and cards castable from graveyard or exile. */
const EXTRA_GAP = 28;

/**
 * Your hand, fanned along the bottom edge. A click picks a playable card up
 * (it rises, the main button names it, its auto-pay lands light up); a second
 * click, the button or a drop on the table plays it, and Esc puts it back.
 */
export function Hand({ playerId, stageWidth, top }: { playerId: PlayerId; stageWidth: number; top: number }) {
  const hand = useGameStore((s) => s.gameState?.players[playerId]?.hand);
  const objects = useGameStore((s) => s.gameState?.objects);
  const legalActionsByObject = useGameStore((s) => s.legalActionsByObject);
  // The engine's cost for each castable card, after reductions and taxes. It
  // comes with your priority; between your windows the last figures stay.
  const liveCosts = useGameStore((s) => s.spellCosts);
  const gameNumber = useGameStore((s) => s.gameState?.game_number ?? 1);
  const [cached, setCached] = useState({ game: gameNumber, costs: liveCosts });
  useEffect(() => {
    setCached((prev) => {
      if (Object.keys(liveCosts).length > 0) return { game: gameNumber, costs: liveCosts };
      return prev.game === gameNumber ? prev : { game: gameNumber, costs: liveCosts };
    });
  }, [liveCosts, gameNumber]);
  const spellCosts = cached.game === gameNumber ? cached.costs : liveCosts;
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
  const liftedId = useTableStore((s) => s.liftedId);
  const lift = useTableStore((s) => s.lift);
  const hoverSeq = useRef(0);

  const cards = useMemo(
    () => (hand ?? [])
      .filter((id) => id !== pendingCast)
      .map((id) => objects?.[id])
      .filter((o): o is GameObject => o != null),
    [hand, objects, pendingCast],
  );
  // Cards the engine lets you cast from your graveyard or exile right now
  // (flashback, adventures, foretell…) sit at the end of the hand, labelled.
  // Also cards from exile whoever owns them (Ragavan), and a library top you
  // may play (Courser of Kruphix).
  const fromGraveyard = useCastableZoneObjects("graveyard", playerId);
  const fromExile = useCastableZoneObjects("exile", playerId);
  const fromLibrary = useCastableZoneObjects("library", playerId);
  const extras = useMemo(
    () => [
      ...fromLibrary.map((obj) => ({ obj, chip: obj.owner === playerId ? "Library" : "Their library" })),
      ...fromGraveyard.map((obj) => ({ obj, chip: "Graveyard" })),
      ...fromExile.map((obj) => ({ obj, chip: obj.owner === playerId ? "Exile" : "Their exile" })),
    ],
    [fromLibrary, fromGraveyard, fromExile, playerId],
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

  // A picked-up card that can't be played any more (priority moved on, it
  // left the hand) goes back down.
  useEffect(() => {
    if (liftedId != null && !playable.has(liftedId)) lift(null);
  }, [liftedId, playable, lift]);

  // So does one carried into another priority window (the opponent passed
  // straight back, an ability went on the stack): the button there should
  // offer that window's pass, not the card picked up for the last one.
  const priorityWindow = useGameStore((s) => priorityWindowKey(s.gameState));
  const seenWindow = useRef(priorityWindow);
  useEffect(() => {
    if (seenWindow.current === priorityWindow) return;
    seenWindow.current = priorityWindow;
    if (useTableStore.getState().liftedId != null) lift(null);
  }, [priorityWindow, lift]);

  // A card put back (Esc, played, priority gone) takes its lit lands with it.
  useEffect(() => {
    if (liftedId != null) return;
    hoverSeq.current += 1;
    setPayIds(NO_IDS);
  }, [liftedId, setPayIds]);

  // Esc puts the card back. An open panel takes Esc first.
  useEffect(() => {
    if (liftedId == null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || useTableStore.getState().openPanel || useTableStore.getState().detailId != null) return;
      e.preventDefault();
      e.stopPropagation();
      lift(null);
      // A Space press still going down is cancelled with it: Esc means "not
      // now", and the press must not become a held pass once the card is down.
      // A running held pass stops on the next Esc (one thing per press).
      cancelPassPress();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [liftedId, lift]);

  const onHoverChange = useCallback(
    (id: ObjectId, hovering: boolean) => {
      const seq = ++hoverSeq.current;
      // Off a card, the picked-up card's lands stay lit.
      const lifted = useTableStore.getState().liftedId;
      const shown = hovering && playable.has(id) ? id : lifted;
      if (shown == null || !playable.has(shown)) {
        setPayIds(NO_IDS);
        return;
      }
      void previewPayment(shown).then((ids) => {
        if (seq !== hoverSeq.current || !ids || ids.length === 0) return;
        setPayIds(new Set(ids));
        const state = useGameStore.getState().gameState;
        const name = (i: ObjectId) => state?.objects[i]?.name ?? "";
        // Untapped mana sources auto-pay leaves alone: lands, Treasures,
        // mana creatures that can tap this turn.
        const open = (state?.battlefield ?? [])
          .map((i) => state?.objects[i])
          .filter((o): o is GameObject =>
            o != null
            && o.controller === playerId
            && !o.tapped
            && (o.has_mana_ability === true || o.card_types.core_types.includes("Land"))
            && !(o.has_summoning_sickness === true && o.card_types.core_types.includes("Creature"))
            && !ids.includes(o.id))
          .map((o) => o.name);
        const card = state?.objects[shown];
        if (hovering && shown === id && useTableStore.getState().peekId === id && card) {
          peek(id, [
            ...(costProps(card, useGameStore.getState().spellCosts).note ?? []),
            `Auto-pay taps ${listNames(ids.map(name))}.`,
            open.length ? `Leaves ${listNames(open)} open.` : "Leaves nothing open.",
          ]);
        }
      });
    },
    [playable, setPayIds, peek, playerId],
  );

  // First click picks the card up, the next one plays it.
  const onCardClick = useCallback(
    (id: ObjectId) => {
      if (!playable.has(id)) return;
      if (useTableStore.getState().liftedId === id) {
        playLiftedCard(id);
        return;
      }
      lift(id);
      onHoverChange(id, true);
    },
    [playable, lift, onHoverChange],
  );

  // Overlap more when the hand is wide, so it never runs under the side columns.
  const available = stageWidth - 600;
  const shown = cards.length + extras.length;
  const natural = shown * (CARD_W - OVERLAP) + OVERLAP + (extras.length ? EXTRA_GAP : 0);
  const overlap = natural > available && shown > 1
    ? Math.min(CARD_W * 0.8, CARD_W - (available - CARD_W - (extras.length ? EXTRA_GAP : 0)) / (shown - 1))
    : OVERLAP;

  // The hand is centred, so a play or a draw moves every other card.
  const step = CARD_W - overlap;
  const startX = -((shown - 1) * step + CARD_W + (extras.length && cards.length ? EXTRA_GAP : 0)) / 2;
  const placed: Placed[] = [...cards, ...extras.map((e) => e.obj)].map((obj, i) => ({
    key: `id:${obj.id}`,
    x: startX + i * step + (i >= cards.length && cards.length > 0 ? EXTRA_GAP : 0),
  }));
  const movedAt = useMovedAt(placed);
  // A loose fan: the outer cards turn out and sink a little, less in a big hand.
  const turn = Math.min(2.2, 12 / Math.max(1, shown - 1));
  const fan = (i: number): React.CSSProperties => {
    const d = i - (shown - 1) / 2;
    return { ["--turn" as string]: `${(d * turn).toFixed(2)}deg`, ["--sink" as string]: `${(d * d * turn * 0.95).toFixed(1)}px` };
  };

  return (
    <div
      className="tt-hand"
      data-motion-anchor={`hand:${playerId}`}
      style={{ top, paddingRight: overlap, ["--tt-hand-overlap" as string]: `${-overlap}px` }}
    >
      {cards.map((obj, i) => (
        <TableCard
          key={obj.id}
          style={fan(i)}
          obj={obj}
          size="hd"
          faceSize="normal"
          bare
          marks={playable.has(obj.id) ? ["can"] : []}
          {...costProps(obj, spellCosts)}
          movedAt={movedAt.get(`id:${obj.id}`)}
          selected={liftedId === obj.id}
          repeatable
          draggable={playable.has(obj.id)}
          onHoverChange={onHoverChange}
          onClick={onCardClick}
        />
      ))}
      {extras.map(({ obj, chip }, i) => (
        <TableCard
          key={obj.id}
          obj={obj}
          size="hd"
          faceSize="normal"
          bare
          chip={chip}
          marks={playable.has(obj.id) ? ["can"] : []}
          {...costProps(obj, spellCosts)}
          movedAt={movedAt.get(`id:${obj.id}`)}
          style={{ ...fan(cards.length + i), ...(i === 0 && cards.length > 0 ? { marginLeft: EXTRA_GAP } : {}) }}
          selected={liftedId === obj.id}
          repeatable
          draggable={playable.has(obj.id)}
          onHoverChange={onHoverChange}
          onClick={onCardClick}
        />
      ))}
    </div>
  );
}

/** A cost badge and preview line when the engine's cost isn't the printed one. */
function costProps(obj: GameObject, spellCosts: Record<string, ManaCost>): { cost: ManaCost | null; note?: string[] } {
  const cost = changedCost(spellCosts[String(obj.id)], obj.mana_cost);
  return cost ? { cost, note: [costNote(cost, obj.mana_cost)] } : { cost: null };
}

/** While a hand card is dragged, the table between the hands takes the drop and plays it. */
export function HandDropZone({ top, left, right, height }: { top: number; left: number; right: number; height: number }) {
  const draggingId = useTableStore((s) => s.draggingId);
  // Read the label while the drag lasts; legal actions don't change mid-drag.
  const label = draggingId != null ? playLabel(draggingId) : null;
  if (draggingId == null || !label) return null;
  return (
    <div
      className="tt-drop"
      style={{ top, left, right, height }}
      onDragOver={(e) => {
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
      }}
      onDrop={(e) => {
        e.preventDefault();
        const id = useTableStore.getState().draggingId;
        useTableStore.getState().setDragging(null);
        if (id != null) playLiftedCard(id);
      }}
    >
      Drop to {label.charAt(0).toLowerCase() + label.slice(1)}
    </div>
  );
}

/** "A", "A and B", "A, B and C". */
export function listNames(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** Which cards in a hand you know, drawn or not by the help level of the game. */
function useKnownHand(playerId: PlayerId): ReadonlySet<ObjectId> {
  const gameState = useGameStore((s) => s.gameState);
  const { features } = useAssist();
  return useMemo(
    () => new Set(knownCardsToDraw(knownPileCards(gameState, playerId, "hand"), features.knownCards).map((c) => c.id)),
    [gameState, playerId, features.knownCards],
  );
}

/** Cards of the far hand you can see, as the tops of small cards: every name reads at a glance, hover for the card. */
export function OpenCards({ cards, note }: { cards: readonly GameObject[]; note: string }) {
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  if (cards.length === 0) return null;
  return (
    <div className="tt-open">
      {cards.map((card) => {
        const { frame, plate } = frameOf(card);
        return (
          <span
            key={card.id}
            style={{ ["--frame" as string]: frame, ["--plate" as string]: plate }}
            onMouseEnter={() => peek(card.id, [note])}
            onMouseLeave={() => unpeek(card.id)}
          >
            <b>{card.name}</b>
          </span>
        );
      })}
    </div>
  );
}

/** The names of the cards you know in the opponent's hand. */
export function KnownHand({ playerId }: { playerId: PlayerId }) {
  const known = useKnownHand(playerId);
  const hand = useGameStore((s) => s.gameState?.players[playerId]?.hand ?? NO_HAND);
  const objects = useGameStore((s) => s.gameState?.objects);
  const cards = hand.filter((id) => known.has(id)).map((id) => objects?.[id]).filter((o): o is GameObject => o != null);
  return <OpenCards cards={cards} note={KNOWN_NOTE} />;
}

const KNOWN_NOTE = "In their hand. You've seen it.";

/**
 * The opponent's hand: a small fan of card backs beside their name. Cards you
 * know (revealed by Duress, looked at with Deep-Cavern Bat) lie face up until
 * they leave the hand; hovering one opens its preview.
 */
export function OpponentHand({ playerId, onRead }: { playerId: PlayerId; /** Opens or closes the read panel. */ onRead?: () => void }) {
  const gameState = useGameStore((s) => s.gameState);
  const hand = gameState?.players[playerId]?.hand ?? NO_HAND;
  const objects = gameState?.objects;
  const drawn = useKnownHand(playerId);
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  // Backs are keyed by position, never by card: which card left their hand is not ours to see.
  return (
    <div
      data-motion-anchor={`hand:${playerId}`}
      className="tt-ohand"
    >
      {/* The backs open the read panel. */}
      {onRead && hand.length > 0 && (
        <button
          type="button"
          className="tt-read-open"
          aria-label="Read their hand"
          onClick={onRead}
        />
      )}
      {hand.map((id, i) => {
        const obj = objects?.[id];
        const known = obj && drawn.has(id) ? obj : null;
        return (
          <div
            key={i}
            className={known ? "tt-back tt-known" : "tt-back"}
            data-motion-key={`back:${playerId}:${i}`}
            data-known-card={known ? known.name : undefined}
            aria-label={known ? `${known.name}, in their hand` : undefined}
            style={{ ["--n" as string]: i - (hand.length - 1) / 2, cursor: onRead ? "pointer" : undefined }}
            onClick={onRead}
            onMouseEnter={known ? () => peek(known.id, [KNOWN_NOTE]) : undefined}
            onMouseLeave={known ? () => unpeek(known.id) : undefined}
          >
            {known && <CardFace obj={known} size="small" />}
          </div>
        );
      })}
    </div>
  );
}

const NO_HAND: ObjectId[] = [];
