import { memo, useCallback, useEffect, useMemo, useRef } from "react";

import type { GameObject, Keyword, ManaCost, ObjectId } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { ManaCostSymbols } from "../mana/ManaCostSymbols.tsx";
import { formatCounterType, shouldRenderCardBack } from "../../viewmodel/cardProps.ts";
import { getKeywordDisplayText, isGrantedKeyword, sortKeywords } from "../../viewmodel/keywordProps.ts";
import { CardFace } from "./CardFace.tsx";
import { PermanentFace } from "./PermanentFace.tsx";
import { AimBadges } from "./AimBadges.tsx";
import type { Aim } from "./stackHighlights.ts";
import { AbilityStack, CoinStack } from "./CardCoins.tsx";
import {
  PILE_STEP,
  abilityCoins,
  counterCoins,
  hasKeyword,
  pileUnder,
  ptLook,
  shieldOf,
  showsCantAttackYet,
} from "./cardStates.ts";
import { type CardLook, PLAIN_LOOK } from "./objectMarks.ts";
import { blockedNote } from "./cardNotes.ts";
import { movedTooRecently, pressedLast, rememberPress } from "./settle.ts";
import { useTableStore } from "./tableStore.ts";

/** "perm" is a permanent on the battlefield: a small whole card, as large as its row allows (tableLayout.ts). */
export type CardSize = "perm" | "md" | "hd" | "lg" | "xl";
/** Highlights; "down" slides a card down (a card put on the bottom while mulliganing). */
export type CardMark = "tgt" | "pick" | "pay" | "can" | "dim" | "atk" | "src" | "down";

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
const RING_MARKS: ReadonlySet<CardMark> = new Set<CardMark>(["tgt", "pick", "pay", "can", "atk", "src"]);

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

/** Word chips that aren't counters: a Class's level, your own face-down card. */
function statusChips(obj: GameObject): string[] {
  const chips: string[] = [];
  // CR 716.3: a Class's level. CR 708.2: your own face-down permanent is drawn
  // face up for you; the mark says the opponent sees a 2/2 back.
  if (obj.class_level != null) chips.push(`Level ${obj.class_level}`);
  if (obj.face_down && !shouldRenderCardBack(obj)) chips.push("Face down");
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
  /** The spells and abilities on the stack that point at it, as small round pictures. */
  aimedBy?: readonly Aim[];
  /** Lasting marks drawn on the card ("Island", "Copy", "Return at end step"). */
  tags?: readonly string[];
  /** States the card's frame draws (leaving, borrowed, changed this turn). Battlefield only. */
  look?: CardLook;
  /** How many of a pile a payment will tap, when not all of it: those copies lift out. */
  paying?: number;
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
  /** A playable hand card can be dragged onto the table. */
  draggable?: boolean;
  /** Attacking or blocking: stands upright in the middle even when tapped. */
  fighting?: boolean;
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
  aimedBy,
  tags,
  look = PLAIN_LOOK,
  paying = 0,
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
  draggable = false,
  fighting = false,
}: TableCardProps) {
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  // The card and the prompt a press began on. A click is honoured only when
  // both are unchanged at release, so a reflowed row or a new prompt arriving
  // mid-click never turns into a play the player didn't aim at.
  const pressedOn = useRef<{ id: ObjectId; waitingFor: unknown } | null>(null);
  const tapped = obj.tapped && !bare;
  const pt = bare ? null : ptLook(obj, look);
  const loyalty = !bare && pt == null && obj.loyalty != null ? obj.loyalty : null;
  const chips = bare ? [] : statusChips(obj);
  const badges = useGameStore((s) =>
    bare ? NO_KEYWORDS : (s.gameState?.derived?.battlefield_keyword_badges?.[String(obj.id)] ?? NO_KEYWORDS),
  );
  const gained = useMemo(() => grantedKeywords(badges, obj.base_keywords ?? NO_KEYWORDS), [badges, obj.base_keywords]);
  const coins = useMemo(() => (bare ? [] : counterCoins(obj, look)), [bare, obj, look]);
  const abilities = useMemo(() => (bare ? [] : abilityCoins(obj, badges, look)), [bare, obj, badges, look]);
  const cantAttackYet = useGameStore((s) => !bare && showsCantAttackYet(obj, s.gameState?.active_player, s.gameState?.phase));
  const viewer = usePlayerId();
  const keywords = obj.keywords ?? NO_KEYWORDS;
  const shield = bare ? null : shieldOf(keywords);
  const steel = !bare && hasKeyword(keywords, "Indestructible");
  const phasedOut = !bare && obj.phase_status?.status === "PhasedOut";
  const under = bare ? 0 : pileUnder(count);

  const onEnter = useCallback(() => {
    const gainedLine = gained.length ? [`Has ${gained.join(", ")} (not printed on the card).`] : [];
    const sickLine = cantAttackYet ? ["It came in this turn, so it can't attack yet."] : [];
    const store = useGameStore.getState();
    const blocked = blockedNote(obj, store.gameState?.objects, store.activationBlockReasons[String(obj.id)]);
    peek(obj.id, [...statNote(obj), ...gainedLine, ...sickLine, ...blocked, ...(note ?? [])]);
    onHoverChange?.(obj.id, true);
  }, [peek, obj, note, gained, cantAttackYet, onHoverChange]);
  const onLeave = useCallback(() => {
    unpeek(obj.id);
    onHoverChange?.(obj.id, false);
  }, [unpeek, obj.id, onHoverChange]);
  // A card that leaves under the pointer (played from hand, died) never sees
  // mouseleave; drop its preview when it goes.
  useEffect(() => () => useTableStore.getState().unpeek(obj.id), [obj.id]);

  const classes = [
    "tt-card",
    size === "perm" ? "tt-perm-slot" : `tt-${size}`,
    tapped ? "tt-tapped" : "",
    count > 1 ? (under > 0 ? "tt-pile" : "tt-stk") : "",
    selected ? "tt-sel" : "",
    !bare && look.borrowed ? "tt-borrowed" : "",
    fighting ? "tt-fighting" : "",
    cantAttackYet ? "tt-sick" : "",
    phasedOut ? "tt-phased" : "",
    ...marks.map((m) => `tt-${m}`),
  ].filter(Boolean).join(" ");
  const face = size === "perm" ? <PermanentFace obj={obj} /> : <CardFace obj={obj} size={faceSize} />;
  const cardStyle = under > 0 ? { ...style, ["--tt-fan" as string]: `${under * PILE_STEP}px` } : style;

  return (
    <button
      type="button"
      className={classes}
      style={cardStyle}
      aria-label={obj.name}
      aria-pressed={selected || undefined}
      data-object-id={obj.id}
      data-motion-members={members && members.length > 1 ? members.join(" ") : undefined}
      onPointerDown={(event) => {
        if (!onCardBox(event)) {
          pressedOn.current = null;
          return;
        }
        const aimedAt = members ?? [obj.id];
        if (movedTooRecently(movedAt, performance.now()) && !pressedLast(aimedAt, obj.tapped)) {
          pressedOn.current = null;
          refuse(event.currentTarget);
          return;
        }
        rememberPress(aimedAt, obj.tapped);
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
      // Right-click opens the card's full text.
      onContextMenu={(event) => {
        event.preventDefault();
        useTableStore.getState().openDetail(obj.id);
      }}
      draggable={draggable || undefined}
      onDragStart={draggable ? (event) => {
        event.dataTransfer.setData("text/plain", String(obj.id));
        event.dataTransfer.effectAllowed = "move";
        pressedOn.current = null;
        useTableStore.getState().setDragging(obj.id);
      } : undefined}
      onDragEnd={draggable ? () => useTableStore.getState().setDragging(null) : undefined}
    >
      {Array.from({ length: under }, (_, i) => (
        // Copies of a pile fan out to the right under the top card.
        <span
          key={`u${i}`}
          className={i < paying ? "tt-und tt-und-pay" : "tt-und"}
          style={{ transform: `translate(${(under - i) * PILE_STEP}px, 0)` }}
        >
          {face}
        </span>
      ))}
      {!bare && look.borrowed && <span className={obj.owner === viewer ? "tt-sleeve tt-sleeve-near" : "tt-sleeve"} />}
      {face}
      {/* Violet: it leaves at the end of the turn (mist over the art), or goes back to its owner then. */}
      {!bare && look.leaving && <span className="tt-fxw"><span className="tt-mist" /></span>}
      {!bare && (look.leaving || look.thisTurn.includes("Control")) && <span className="tt-glint" />}
      {!bare && look.lostAbilities && <span className="tt-mute" />}
      {shield?.shield && (
        <span className="tt-fxw">
          <span className={shield.color ? `tt-hexl tt-pro-${shield.color}` : "tt-hexl"} />
          <span className="tt-sheen" />
        </span>
      )}
      {(steel || shield?.shield) && (
        <span className={["tt-edge", steel ? "tt-steel" : shield?.color ? `tt-shield tt-pro-${shield.color}` : "tt-shield"].join(" ")} />
      )}
      {pt && (
        <span className={["tt-pt", pt.ring ? "tt-brief" : "", pt.big ? "tt-big" : "", pt.dim ? "tt-pt-dim" : ""].filter(Boolean).join(" ")}>
          <span className={pt.powerClass || undefined}>{pt.power}</span>
          /
          <span className={pt.toughnessClass || undefined}>{pt.toughness}</span>
        </span>
      )}
      {loyalty != null && <span className="tt-pt">{loyalty}</span>}
      {!bare && obj.damage_marked > 0 && <span className="tt-dmg" title={`${obj.damage_marked} damage this turn`}>{obj.damage_marked}</span>}
      {/* It stands upright in the middle, so a mark says it is tapped. */}
      {fighting && tapped && <span className="tt-tapmark" role="img" aria-label="Tapped"><i className="ms ms-tap" /></span>}
      <CoinStack coins={coins} below={chips.length} />
      <AbilityStack coins={abilities} />
      {chips.map((c, i) => (
        <span key={c} className="tt-ctr" style={i > 0 ? { top: 22 + i * 20 } : undefined}>{c}</span>
      ))}
      {tags && tags.length > 0 && (
        <span className="tt-tags">
          {tags.map((tag) => <span key={tag} className="tt-tag">{tag}</span>)}
        </span>
      )}
      <AimBadges by={aimedBy} />
      {chip && <span className="tt-chip">{chip}</span>}
      {cost && (
        <span className="tt-cost">
          <ManaCostSymbols cost={cost} size="xs" />
        </span>
      )}
      {count > 1 && <span className="tt-cnt">×{count}</span>}
      {/* A highlight ring drawn again on top, so a sleeve, a glint or a pile's
          copies never cover it. */}
      {!bare && marks.some((m) => RING_MARKS.has(m)) && <span className="tt-card-ring" />}
    </button>
  );
});

/** An empty outline where a permanent stood until it died this turn. */
export function GhostSlot({ obj, style }: { obj: GameObject; style?: React.CSSProperties }) {
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  return (
    <div
      className="tt-card tt-perm-slot tt-ghost"
      style={style}
      aria-hidden
      onMouseEnter={() => peek(obj.id, ["Left the battlefield this turn. Its spot stays empty until the turn ends."])}
      onMouseLeave={() => unpeek(obj.id)}
    >
      <PermanentFace obj={obj} />
    </div>
  );
}

export type { ObjectId };
