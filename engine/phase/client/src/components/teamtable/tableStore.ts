import { create } from "zustand";

import type { AttackTarget, GameState, ObjectId } from "../../adapter/types.ts";
import type { TakebackOffer } from "./takeback.ts";

/**
 * Which priority window the table shows: a new spell on the stack, the next
 * step, the next turn or the next game is a different decision, even when the
 * prompt reads the same (main 1 to main 2 with an empty stack). Mana
 * abilities don't change it, so a land tapped by hand keeps a picked-up card
 * in the air.
 */
export function priorityWindowKey(g: GameState | null | undefined): string {
  if (!g) return "";
  // A partial state (a snapshot before the first full one) may carry no stack.
  const stack = g.stack ?? [];
  return `${g.game_number ?? 1}:${g.turn_number}:${g.phase}:${stack.length}:${stack[stack.length - 1]?.id ?? ""}`;
}

/** Presentation-only state of the team table: what is hovered and highlighted. */
interface TableUiState {
  /** The card shown in the large preview on the left. */
  peekId: ObjectId | null;
  /** A card shown there by name, with no game object (the read panel's rows). */
  peekName: string | null;
  /** Lines under the preview: what the card face doesn't say. */
  peekNote: string[];
  /** Lands the engine says auto-pay would tap for the hovered hand card. */
  payIds: ReadonlySet<ObjectId>;
  /** Stack entry under the pointer: its source and targets are ringed. */
  stackFocusId: ObjectId | null;
  openPanel: "stops" | "menu" | "more" | "report" | "keys" | "settings" | null;
  /** Where a right-click on the bare table opened the passing menu (stage px); null: under the ▾ button. */
  menuAt: { left: number; top: number } | null;
  /**
   * The hand card the player picked up. A click only picks a card up; a second
   * click, the main button or a drop on the table plays it, and Esc puts it back.
   */
  liftedId: ObjectId | null;
  /** The hand card being dragged toward the table. */
  draggingId: ObjectId | null;
  /** The card whose full text is open (right-click). */
  detailId: ObjectId | null;
  /** Attackers sent at a planeswalker or battle instead of the player. */
  attackAims: ReadonlyMap<ObjectId, AttackTarget>;
  /** The attacker just picked: a click on a planeswalker or player now aims it. */
  aimingAttacker: ObjectId | null;
  /** What Z and the Take back button do (undo, or asking for a takeback); null where table help is off. */
  takeback: TakebackOffer | null;
  /**
   * Attack all was pressed with a planeswalker or battle to choose from: the
   * next click on one, or on a player, says where every attacker goes.
   */
  aimingAll: boolean;
  peek: (id: ObjectId, note?: string[]) => void;
  unpeek: (id: ObjectId) => void;
  peekCard: (name: string, note?: string[]) => void;
  unpeekCard: (name: string) => void;
  setPayIds: (ids: ReadonlySet<ObjectId>) => void;
  setStackFocus: (id: ObjectId | null) => void;
  setOpenPanel: (panel: TableUiState["openPanel"]) => void;
  openMenuAt: (at: { left: number; top: number }) => void;
  setTakeback: (takeback: TakebackOffer | null) => void;
  lift: (id: ObjectId | null) => void;
  setDragging: (id: ObjectId | null) => void;
  openDetail: (id: ObjectId | null) => void;
  aimAttacker: (attacker: ObjectId, target: AttackTarget | null) => void;
  setAimingAttacker: (id: ObjectId | null) => void;
  setAimingAll: (on: boolean) => void;
  clearAttackAims: () => void;
  reset: () => void;
}

const NONE: ReadonlySet<ObjectId> = new Set();
const NO_AIMS: ReadonlyMap<ObjectId, AttackTarget> = new Map();

export const useTableStore = create<TableUiState>((set, get) => ({
  peekId: null,
  peekName: null,
  peekNote: [],
  payIds: NONE,
  stackFocusId: null,
  openPanel: null,
  menuAt: null,
  takeback: null,
  liftedId: null,
  draggingId: null,
  detailId: null,
  attackAims: NO_AIMS,
  aimingAttacker: null,
  aimingAll: false,
  peek: (id, note = []) => set({ peekId: id, peekName: null, peekNote: note }),
  unpeek: (id) => {
    if (get().peekId === id) set({ peekId: null, peekNote: [], payIds: NONE });
  },
  peekCard: (name, note = []) => set({ peekId: null, peekName: name, peekNote: note }),
  unpeekCard: (name) => {
    if (get().peekName === name) set({ peekName: null, peekNote: [] });
  },
  setPayIds: (ids) => set({ payIds: ids }),
  setStackFocus: (id) => set({ stackFocusId: id }),
  setOpenPanel: (panel) => set({ openPanel: panel, menuAt: null }),
  openMenuAt: (at) => set({ openPanel: "menu", menuAt: at }),
  setTakeback: (takeback) => set({ takeback }),
  lift: (id) => set({ liftedId: id }),
  setDragging: (id) => set({ draggingId: id }),
  openDetail: (id) => set({ detailId: id, peekId: null, peekName: null, peekNote: [] }),
  aimAttacker: (attacker, target) => {
    const next = new Map(get().attackAims);
    if (target) next.set(attacker, target);
    else next.delete(attacker);
    set({ attackAims: next });
  },
  setAimingAttacker: (id) => set({ aimingAttacker: id }),
  setAimingAll: (on) => set({ aimingAll: on }),
  clearAttackAims: () => set({ attackAims: NO_AIMS, aimingAttacker: null, aimingAll: false }),
  reset: () => set({
    peekId: null, peekName: null, peekNote: [], payIds: NONE, stackFocusId: null, openPanel: null, menuAt: null,
    liftedId: null, draggingId: null, detailId: null, attackAims: NO_AIMS, aimingAttacker: null, aimingAll: false,
  }),
}));

export const NO_IDS = NONE;
