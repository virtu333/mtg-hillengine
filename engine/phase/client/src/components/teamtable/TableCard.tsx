import { memo, useCallback, useEffect, useMemo, useRef } from "react";

import type { GameObject, Keyword, ManaCost, ObjectId } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { ManaCostSymbols } from "../mana/ManaCostSymbols.tsx";
import { computePTDisplay, formatCounterType, shouldRenderCardBack } from "../../viewmodel/cardProps.ts";
import { getKeywordDisplayText, isGrantedKeyword, sortKeywords } from "../../viewmodel/keywordProps.ts";
import { CardFace } from "./CardFace.tsx";
import { blockedNote } from "./cardNotes.ts";
import { movedTooRecently } from "./settle.ts";
import { useTableStore } from "./tableStore.ts";

export type CardSize = "sm" | "md" | "hd" | "lg" | "xl";
/** Highlights and positions; "up" and "down" slide a card toward the middle (attacking, blocking). */
export type CardMark = "tgt" | "pick" | "pay" | "can" | "dim" | "atk" | "src" | "up" | "down";

/** Layout width a card takes in a row, tapped or not (tapped cards rotate in place). */
export function cardLayoutWidth(size: CardSize, tapped: boolean): number {
  switch (size) {
    case "sm":
      return tapped ? 108 : 78;
    case "md":
      return tapped ? 140 : 100;
    case "hd":
      return 130;
    case "lg":
      return 168;
    case "xl":
      return 220;
  }
}

/** What the face doesn't say about P/T and counters, for the preview note. */
export function statNote(obj: GameObject): string[] {
  const lines: string[] = [];
  if (obj.power != null && obj.toughness != null && obj.base_power != null && obj.base_toughness != null) {
    const changed = obj.power !== obj.base_power || obj.toughness !== obj.base_toughness;
    if (changed) lines.push(`${obj.power}/${obj.toughness}: printed ${obj.base_power}/${obj.base_toughness}.`);
  }
  if (obj.damage_marked > 0) lines.push(`${obj.damage_marked} damage marked this turn.`);
  const counters = Object.entries(obj.counters).filter(([, n]) => (n ?? 0) > 0);
  if (counters.length > 0) {
    lines.push(counters.map(([type, n]) => `${n} ${formatCounterType(type)}`).join(", ") + (counters.length === 1 && counters[0][1] === 1 ? " counter." : " counters."));
  }
  return lines;
}

const NO_KEYWORDS: Keyword[] = [];

/**
 * Keywords the permanent has now but wasn't printed with (an Aura's flying, a
 * lord's menace), from the engine's live badge list. Printed ones are on the
 * card image already.
 */
export function grantedKeywords(badges: readonly Keyword[], base: readonly Keyword[]): string[] {
  return sortKeywords([...badges])
    .filter((kw) => isGrantedKeyword(kw, [...base]))
    .map(getKeywordDisplayText);
}

function counterChips(obj: GameObject): string[] {
  const chips: string[] = [];
  // CR 716.3: a Class's level. CR 708.2: your own face-down permanent is drawn
  // face up for you; the mark says the opponent sees a 2/2 back.
  if (obj.class_level != null) chips.push(`Level ${obj.class_level}`);
  if (obj.face_down && !shouldRenderCardBack(obj)) chips.push("Face down");
  for (const [type, n] of Object.entries(obj.counters)) {
    if (!n || n <= 0 || type === "loyalty") continue;
    if (type === "P1P1") chips.push(`+${n}`);
    else if (type === "M1M1") chips.push(`−${n}`);
    else chips.push(`${n} ${type}`);
  }
  return chips;
}

interface TableCardProps {
  obj: GameObject;
  size: CardSize;
  /** Members of a stacked group (identical lands), shown as ×N. */
  count?: number;
  /** Every card a stacked group stands for, for the motion layer. */
  members?: readonly ObjectId[];
  marks?: readonly CardMark[];
  chip?: string | null;
  /** Lasting marks drawn on the card ("Exile at end step", "Island", "Copy"). */
  tags?: readonly string[];
  /** Extra preview lines (how auto-pay would pay, why it can't be cast…). */
  note?: string[];
  /** What casting it costs now, when that isn't the printed cost (hand cards). */
  cost?: ManaCost | null;
  /** Hide P/T and counters (hand, stack, viewers). */
  bare?: boolean;
  selected?: boolean;
  faceSize?: "small" | "normal" | "large";
  onClick?: (objectId: ObjectId, event: React.MouseEvent<HTMLButtonElement>) => void;
  onHoverChange?: (objectId: ObjectId, hovering: boolean) => void;
  style?: React.CSSProperties;
  /** When this card last moved in its row (performance.now()); a press soon after is dropped. */
  movedAt?: number;
  /** A pile takes clicks in quick succession (tap three lands by clicking one spot). */
  repeatable?: boolean;
}

/**
 * Whether a pointer event landed on the card's own box. A raised hand card
 * keeps a hover bridge below its face (its ::after) so the pointer can travel
 * down without dropping the card. The strip belongs to the button, but a
 * press on it is not a press on the card.
 */
export function onCardBox(event: { clientX: number; clientY: number; target: EventTarget | null; currentTarget: Element }): boolean {
  // A chip, badge or counter that sits past the card's edge is still the card.
  if (event.target !== event.currentTarget) return true;
  const box = event.currentTarget.getBoundingClientRect();
  return event.clientX >= box.left && event.clientX <= box.right && event.clientY >= box.top && event.clientY <= box.bottom;
}

/** A dropped click shows as a short shake, so the player knows to click again. */
function refuse(el: HTMLElement): void {
  el.classList.remove("tt-nope");
  void el.offsetWidth;
  el.classList.add("tt-nope");
  window.setTimeout(() => el.classList.remove("tt-nope"), 260);
}

/**
 * One card on the team table. The click handler receives the card it was bound
 * to. A click is dropped when the card moved in the last moment before the
 * press (the row reflowed under a pointer that was already on its way), when
 * the press began on a different card, or when the prompt changed mid-click,
 * so a click never lands on the card that slid in.
 */
export const TableCard = memo(function TableCard({
  obj,
  size,
  count = 1,
  members,
  marks = [],
  chip,
  tags,
  note,
  cost,
  bare = false,
  selected = false,
  faceSize = "small",
  onClick,
  onHoverChange,
  style,
  movedAt,
  repeatable = false,
}: TableCardProps) {
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  // The card and the prompt a press began on. A click is honoured only when
  // both are unchanged at release, so a reflowed row or a new prompt arriving
  // mid-click never turns into a play the player didn't aim at.
  const pressedOn = useRef<{ id: ObjectId; waitingFor: unknown } | null>(null);
  const tapped = obj.tapped && !bare;
  const pt = bare ? null : computePTDisplay(obj);
  const loyalty = !bare && pt == null && obj.loyalty != null ? obj.loyalty : null;
  const chips = bare ? [] : counterChips(obj);
  const badges = useGameStore((s) =>
    bare ? NO_KEYWORDS : (s.gameState?.derived?.battlefield_keyword_badges?.[String(obj.id)] ?? NO_KEYWORDS),
  );
  const gained = useMemo(() => grantedKeywords(badges, obj.base_keywords ?? NO_KEYWORDS), [badges, obj.base_keywords]);

  const onEnter = useCallback(() => {
    const gainedLine = gained.length ? [`Has ${gained.join(", ")} (not printed on the card).`] : [];
    const store = useGameStore.getState();
    const blocked = blockedNote(obj, store.gameState?.objects, store.activationBlockReasons[String(obj.id)]);
    peek(obj.id, [...statNote(obj), ...gainedLine, ...blocked, ...(note ?? [])]);
    onHoverChange?.(obj.id, true);
  }, [peek, obj, note, gained, onHoverChange]);
  const onLeave = useCallback(() => {
    unpeek(obj.id);
    onHoverChange?.(obj.id, false);
  }, [unpeek, obj.id, onHoverChange]);
  // A card that leaves under the pointer (played from hand, died) never sees
  // mouseleave; drop its preview when it goes.
  useEffect(() => () => useTableStore.getState().unpeek(obj.id), [obj.id]);

  const classes = [
    "tt-card",
    `tt-${size}`,
    tapped ? "tt-tapped" : "",
    count > 1 ? "tt-stk" : "",
    selected ? "tt-sel" : "",
    ...marks.map((m) => `tt-${m}`),
  ].filter(Boolean).join(" ");

  return (
    <button
      type="button"
      className={classes}
      style={style}
      aria-label={obj.name}
      data-object-id={obj.id}
      data-motion-members={members && members.length > 1 ? members.join(" ") : undefined}
      onPointerDown={(event) => {
        if (!onCardBox(event)) {
          pressedOn.current = null;
          return;
        }
        if (movedTooRecently(movedAt, performance.now())) {
          pressedOn.current = null;
          refuse(event.currentTarget);
          return;
        }
        pressedOn.current = { id: obj.id, waitingFor: useGameStore.getState().waitingFor };
      }}
      onClick={(event) => {
        const pressed = pressedOn.current;
        pressedOn.current = null;
        // Keyboard activation has no press; it acts on the focused card.
        const keyboard = event.detail === 0;
        if (!keyboard && !onCardBox(event)) return;
        if (!keyboard && (pressed?.id !== obj.id || pressed.waitingFor !== useGameStore.getState().waitingFor)) {
          if (pressed) refuse(event.currentTarget);
          return;
        }
        // Only the first click of a double-click acts, except on a pile,
        // where each click takes the next card.
        if (event.detail > 1 && !repeatable) return;
        onClick?.(obj.id, event);
      }}
      onMouseEnter={onEnter}
      onMouseLeave={onLeave}
      onFocus={onEnter}
      onBlur={onLeave}
    >
      <CardFace obj={obj} size={faceSize} />
      {pt && (
        <span className="tt-pt">
          <span className={pt.powerColor === "green" ? "up" : pt.powerColor === "red" ? "down" : undefined}>{pt.power}</span>
          /
          <span className={pt.toughnessColor === "green" ? "up" : pt.toughnessColor === "red" ? "down" : undefined}>{pt.toughness}</span>
        </span>
      )}
      {loyalty != null && <span className="tt-pt">{loyalty}</span>}
      {chips.map((c, i) => (
        <span key={c} className="tt-ctr" style={i > 0 ? { top: 22 + i * 20 } : undefined}>{c}</span>
      ))}
      {gained.length > 0 && <span className="tt-kw">{gained.join(" · ")}</span>}
      {tags && tags.length > 0 && (
        <span className="tt-tags">
          {tags.map((tag) => <span key={tag} className="tt-tag">{tag}</span>)}
        </span>
      )}
      {chip && <span className="tt-chip">{chip}</span>}
      {cost && (
        <span className="tt-cost">
          <ManaCostSymbols cost={cost} size="xs" />
        </span>
      )}
      {count > 1 && <span className="tt-cnt">×{count}</span>}
    </button>
  );
});

/** An empty outline where a permanent stood until it died this turn. */
export function GhostSlot({ obj, size }: { obj: GameObject; size: CardSize }) {
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  return (
    <div
      className={`tt-card tt-${size} tt-ghost`}
      aria-hidden
      onMouseEnter={() => peek(obj.id, ["Left the battlefield this turn. Its spot stays empty until the turn ends."])}
      onMouseLeave={() => unpeek(obj.id)}
    >
      <CardFace obj={obj} />
    </div>
  );
}

export type { ObjectId };
