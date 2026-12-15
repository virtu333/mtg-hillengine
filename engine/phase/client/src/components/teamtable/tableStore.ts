import { create } from "zustand";

import type { ObjectId } from "../../adapter/types.ts";

/** Presentation-only state of the team table: what is hovered and highlighted. */
interface TableUiState {
  /** The card shown in the large preview on the left. */
  peekId: ObjectId | null;
  /** Lines under the preview: what the card face doesn't say. */
  peekNote: string[];
  /** Lands the engine says auto-pay would tap for the hovered hand card. */
  payIds: ReadonlySet<ObjectId>;
  /** Stack entry under the pointer: its source and targets are ringed. */
  stackFocusId: ObjectId | null;
  openPanel: "stops" | "menu" | "more" | "report" | null;
  peek: (id: ObjectId, note?: string[]) => void;
  unpeek: (id: ObjectId) => void;
  setPayIds: (ids: ReadonlySet<ObjectId>) => void;
  setStackFocus: (id: ObjectId | null) => void;
  setOpenPanel: (panel: TableUiState["openPanel"]) => void;
  reset: () => void;
}

const NONE: ReadonlySet<ObjectId> = new Set();

export const useTableStore = create<TableUiState>((set, get) => ({
  peekId: null,
  peekNote: [],
  payIds: NONE,
  stackFocusId: null,
  openPanel: null,
  peek: (id, note = []) => set({ peekId: id, peekNote: note }),
  unpeek: (id) => {
    if (get().peekId === id) set({ peekId: null, peekNote: [], payIds: NONE });
  },
  setPayIds: (ids) => set({ payIds: ids }),
  setStackFocus: (id) => set({ stackFocusId: id }),
  setOpenPanel: (panel) => set({ openPanel: panel }),
  reset: () => set({ peekId: null, peekNote: [], payIds: NONE, stackFocusId: null, openPanel: null }),
}));

export const NO_IDS = NONE;
