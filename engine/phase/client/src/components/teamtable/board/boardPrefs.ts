import { create } from "zustand";
import { persist } from "zustand/middleware";

import { boardById, type BoardId } from "./boards.ts";

/**
 * The player's board and whether its room sound plays. Kept on this device;
 * each player picks their own, and the other player never sees it.
 */
interface BoardPrefsState {
  board: BoardId;
  sound: boolean;
  setBoard: (board: BoardId) => void;
  setSound: (on: boolean) => void;
}

export const useBoardPrefs = create<BoardPrefsState>()(
  persist(
    (set) => ({
      board: "felt",
      sound: false,
      setBoard: (board) => set({ board }),
      setSound: (sound) => set({ sound }),
    }),
    {
      name: "hill-table-board",
      version: 1,
      // A board saved by a later build that this one doesn't have falls back to Felt.
      merge: (saved, current) => {
        const s = (saved ?? {}) as Partial<BoardPrefsState>;
        return { ...current, board: boardById(s.board).id, sound: s.sound === true };
      },
    },
  ),
);
