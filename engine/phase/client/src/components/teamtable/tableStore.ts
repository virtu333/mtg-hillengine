import { create } from "zustand";

import type { ObjectId } from "../../adapter/types.ts";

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
  openPanel: "stops" | "menu" | "more" | "report" | "keys" | null;
  /** What Z does on this table (undo, or asking for a takeback); null where table help is off. */
  takeback: (() => void) | null;
  peek: (id: ObjectId, note?: string[]) => void;
  unpeek: (id: ObjectId) => void;
  peekCard: (name: string, note?: string[]) => void;
  unpeekCard: (name: string) => void;
  setPayIds: (ids: ReadonlySet<ObjectId>) => void;
  setStackFocus: (id: ObjectId | null) => void;
  setOpenPanel: (panel: TableUiState["openPanel"]) => void;
  setTakeback: (takeback: (() => void) | null) => void;
  reset: () => void;
}

const NONE: ReadonlySet<ObjectId> = new Set();

export const useTableStore = create<TableUiState>((set, get) => ({
  peekId: null,
  peekName: null,
  peekNote: [],
  payIds: NONE,
  stackFocusId: null,
  openPanel: null,
  takeback: null,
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
  setOpenPanel: (panel) => set({ openPanel: panel }),
  setTakeback: (takeback) => set({ takeback }),
  reset: () => set({ peekId: null, peekName: null, peekNote: [], payIds: NONE, stackFocusId: null, openPanel: null }),
}));

export const NO_IDS = NONE;
