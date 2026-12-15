import { create } from "zustand";

import type { CheckLine, HandMoves, Mark, ReadMark } from "./readModel.ts";

/**
 * Team table (mtg-hillengine fork): the read panel's own state, the player's
 * marks and notes. Kept per match and seat in localStorage, so a reload or a
 * reconnect keeps the read. Each game of a match starts a fresh read; earlier
 * games are kept for the after-match review.
 */

export interface ReadNote {
  turn: number;
  /** Whose turn it was, as shown: "You" or their name. */
  who: string;
  text: string;
}

export interface ReadCheck {
  /** What showed their hand: "Duress", or a plain "Their hand" when the source is unknown. */
  source: string;
  turn: number;
  lines: CheckLine[];
}

export interface GameRead {
  marks: Record<string, ReadMark & { name: string }>;
  notes: ReadNote[];
  /** Their draws this game, as far as this seat saw them. */
  draws: number;
  /** The list the player chose to read against; null = the panel's guess. */
  deck: string | null;
  /** The last time their whole hand was seen, and how the marks fared. */
  check: ReadCheck | null;
  /** Turns their unknown cards arrived since their hand was last fully known; null before that. */
  slots: number[] | null;
}

interface StoredRead {
  open: boolean;
  game: number;
  games: Record<number, GameRead>;
}

interface ReadState extends StoredRead {
  /** Storage key: match and seat. Null until the table loads one. */
  key: string | null;
  load: (key: string, game: number) => void;
  setOpen: (open: boolean) => void;
  setMark: (cardKey: string, name: string, mark: Mark | null, at: Pick<ReadMark, "turn" | "draws">) => void;
  setWhy: (cardKey: string, why: string) => void;
  addNote: (note: ReadNote) => void;
  setDeck: (deck: string | null) => void;
  /** Their hand changed: count unseen arrivals as draws, and note on each mark when a card left. */
  noteHandMoves: (moves: HandMoves) => void;
  /** Their whole hand was seen: record the check, note it, clear the marks, start stamping new cards. */
  applyCheck: (check: ReadCheck, note: ReadNote | null) => void;
  setSlots: (slots: number[] | null) => void;
}

const STORAGE_PREFIX = "phase-team-read:";

export function emptyGameRead(): GameRead {
  return { marks: {}, notes: [], draws: 0, deck: null, check: null, slots: null };
}

function readStored(key: string): StoredRead | null {
  try {
    const raw = localStorage.getItem(STORAGE_PREFIX + key);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as StoredRead;
    if (typeof parsed !== "object" || parsed == null || typeof parsed.games !== "object") return null;
    return parsed;
  } catch {
    return null;
  }
}

function writeStored(key: string | null, state: StoredRead): void {
  if (!key) return;
  try {
    localStorage.setItem(STORAGE_PREFIX + key, JSON.stringify({ open: state.open, game: state.game, games: state.games, at: Date.now() }));
  } catch {
    // Storage full or blocked: the read still works for this page.
  }
}

/** Matches whose reads stay in storage. Every match writes its own key, so older ones are dropped. */
export const KEPT_READS = 30;

/**
 * Drops all but the `KEPT_READS` most recently written reads, never the one in
 * use. A read saved before reads carried a time can't be placed: it is given
 * the time now and kept this once, so it ages out behind newer reads later.
 */
function pruneStored(inUse: string): void {
  try {
    const reads: { key: string; at: number }[] = [];
    const undated: { key: string; value: Record<string, unknown> }[] = [];
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (!key?.startsWith(STORAGE_PREFIX) || key === STORAGE_PREFIX + inUse) continue;
      let at = 0;
      try {
        const value = JSON.parse(localStorage.getItem(key) ?? "{}") as Record<string, unknown>;
        if (value.at === undefined) {
          undated.push({ key, value });
          continue;
        }
        at = Number(value.at) || 0;
      } catch {
        // Unreadable: dropped first.
      }
      reads.push({ key, at });
    }
    reads.sort((a, b) => b.at - a.at);
    for (const { key } of reads.slice(KEPT_READS - 1)) localStorage.removeItem(key);
    // Stamped after the removals, each on its own: a stamp makes the read a
    // little longer, which full storage refuses.
    const now = Date.now();
    for (const { key, value } of undated) {
      try {
        localStorage.setItem(key, JSON.stringify({ ...value, at: now }));
      } catch {
        // Full: it stays undated and is kept again next time.
      }
    }
  } catch {
    // Storage blocked: nothing to prune.
  }
}

export const useReadStore = create<ReadState>((set, get) => {
  /** Update the current game's read and save. */
  const update = (change: (read: GameRead) => GameRead) => {
    const state = get();
    const current = state.games[state.game] ?? emptyGameRead();
    const games = { ...state.games, [state.game]: change(current) };
    set({ games });
    writeStored(state.key, { open: state.open, game: state.game, games });
  };
  return {
    key: null,
    open: false,
    game: 1,
    games: {},
    load: (key, game) => {
      const state = get();
      if (state.key === key && state.game === game) return;
      const stored = state.key === key ? { open: state.open, game: state.game, games: state.games } : readStored(key);
      const games = { ...(stored?.games ?? {}) };
      if (!games[game]) games[game] = emptyGameRead();
      const next = { open: stored?.open ?? false, game, games };
      set({ key, ...next });
      writeStored(key, next);
      if (state.key !== key) pruneStored(key);
    },
    setOpen: (open) => {
      set({ open });
      const state = get();
      writeStored(state.key, { open, game: state.game, games: state.games });
    },
    setMark: (cardKey, name, mark, at) =>
      update((read) => {
        const marks = { ...read.marks };
        if (mark == null) delete marks[cardKey];
        else marks[cardKey] = { turn: at.turn, draws: at.draws, mark, name, why: marks[cardKey]?.mark === mark ? marks[cardKey].why : "" };
        return { ...read, marks };
      }),
    setWhy: (cardKey, why) =>
      update((read) => {
        const mark = read.marks[cardKey];
        if (!mark) return read;
        return { ...read, marks: { ...read.marks, [cardKey]: { ...mark, why: why.trim() } } };
      }),
    addNote: (note) => update((read) => ({ ...read, notes: [...read.notes, note] })),
    setDeck: (deck) => update((read) => ({ ...read, deck })),
    noteHandMoves: (moves) =>
      update((read) => {
        const marks = { ...read.marks };
        for (const move of moves.left) {
          for (const key of move.keys) {
            const mark = marks[key];
            if (mark && mark.left == null) marks[key] = { ...mark, left: read.draws + move.after };
          }
        }
        if (moves.unseenLeft > 0) {
          for (const [key, mark] of Object.entries(marks)) marks[key] = { ...mark, unseen: true };
        }
        return { ...read, marks, draws: read.draws + moves.draws };
      }),
    applyCheck: (check, note) =>
      update((read) => ({
        ...read,
        check,
        marks: {},
        slots: [],
        notes: note ? [...read.notes, note] : read.notes,
      })),
    setSlots: (slots) => update((read) => ({ ...read, slots })),
  };
});

/** The current game's read. */
export function useGameRead(): GameRead {
  return useReadStore((s) => s.games[s.game]) ?? EMPTY;
}

const EMPTY = emptyGameRead();
