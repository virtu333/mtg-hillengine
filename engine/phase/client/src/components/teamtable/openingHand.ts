import { useEffect, useRef, useState } from "react";

import { HIDDEN_CARD_NAME, type GameObject, type ObjectId, type PlayerId, type WaitingFor } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../stores/multiplayerStore.ts";
import { gameNotesKey } from "./GameNotes.tsx";

/**
 * The player's own opening hand in a team game, sent to the workspace's mulligan trainer
 * (PUT /api/auth/opening-hands). The workspace holds it until the match is filed complete, then
 * files it on the deck's Hands tab with the game's result. Only the player's own cards are sent.
 */
export interface OpeningCapture {
  game: number;
  /** Mulligans taken before the first seven here, when the table started watching late (a reload). */
  from: number;
  /** Every seven seen, in order. All but the last were mulliganed. */
  seen: string[][];
  /** The cards put on the bottom, once the hand is kept and play has moved on. */
  bottom: string[] | null;
  /** The first mulligan was free (CR 103.5c), so one card fewer goes to the bottom. */
  free?: boolean;
  /** The hand could not be read back reliably, so nothing is sent. */
  lost?: boolean;
  sent?: boolean;
  /** Sends that failed on the server's side or the network's; given up after MAX_SEND_TRIES. */
  tries?: number;
}

/** Where the player is in the opening, as far as their own hand goes. */
export type OpeningView =
  /** A seven to keep or mulligan, or a kept seven to bottom from: the hand for this mulligan count. */
  | { kind: "decide"; mulligans: number; hand: string[]; free: boolean }
  /** Still in the opening, with no seven to read (a declared mulligan waiting on others). */
  | { kind: "wait" }
  /**
   * The player's opening is over; this is what they kept. `fresh` says no card can have left
   * or joined the hand since: the opponent is still deciding, or this page saw the decision.
   */
  | { kind: "after"; hand: string[]; fresh: boolean };

export function openingView(waitingFor: WaitingFor | null | undefined, me: PlayerId, hand: string[], sawDecision: boolean): OpeningView | null {
  if (!waitingFor) return null;
  if (waitingFor.type === "MulliganDecision") {
    const entry = waitingFor.data.pending.find((e) => e.player === me);
    if (entry) return { kind: "decide", mulligans: entry.mulligan_count, hand, free: waitingFor.data.free_first_mulligan };
    if (waitingFor.data.declared?.some((d) => d.player === me)) return { kind: "wait" };
    return { kind: "after", hand, fresh: true };
  }
  if (waitingFor.type === "OpeningHandBottomCards") {
    return waitingFor.data.pending.some((e) => e.player === me) ? { kind: "wait" } : { kind: "after", hand, fresh: true };
  }
  return { kind: "after", hand, fresh: sawDecision };
}

/** `a` less `b`, one copy at a time; null when `b` holds a card `a` doesn't. */
function minus(a: string[], b: string[]): string[] | null {
  const left = [...a];
  for (const n of b) {
    const i = left.indexOf(n);
    if (i < 0) return null;
    left.splice(i, 1);
  }
  return left;
}

const sameSeven = (a: string[] | undefined, b: string[]) => !!a && a.length === b.length && a.every((n, i) => n === b[i]);

/**
 * One step of watching the opening. The seven on screen is recorded at its mulligan count, so a
 * repeated or late render changes nothing. Once the player's opening is over, the bottom cards are
 * the kept seven less the hand they now hold.
 */
export function stepCapture(prev: OpeningCapture | undefined, game: number, view: OpeningView | null): OpeningCapture | undefined {
  if (!view || view.kind === "wait") return prev;
  const current = prev && prev.game === game ? prev : undefined;
  if (view.kind === "decide") {
    if (current && (current.bottom || current.lost)) return current;
    // Fewer than seven at a decision: Serum Powder after a mulligan redrew a short hand. The
    // kept seven can't be told apart from it, so the hand is not sent.
    if (view.hand.length !== 7) return current && view.hand.length > 0 ? { ...current, lost: true } : current;
    const base = current ?? { game, from: view.mulligans, seen: [], bottom: null, free: view.free };
    const at = view.mulligans - base.from;
    if (at >= 0 && at < base.seen.length && sameSeven(base.seen[at], view.hand) && at === base.seen.length - 1) return base;
    if (at < 0 || at > base.seen.length) return { game, from: view.mulligans, seen: [view.hand], bottom: null, free: view.free };
    return { game, from: base.from, seen: [...base.seen.slice(0, at), view.hand], bottom: null, free: view.free };
  }
  if (!current || current.bottom || current.lost || !current.seen.length) return current;
  // A reload after the keep, once play has started: the hand may have changed since.
  if (!view.fresh) return { ...current, lost: true };
  const kept = current.seen[current.seen.length - 1];
  const bottom = minus(kept, view.hand);
  const mulligans = current.from + current.seen.length - 1;
  // CR 103.5 + 103.5c: one card on the bottom per mulligan, less a free first one.
  const owed = Math.max(0, mulligans - (current.free ? 1 : 0));
  if (!bottom || bottom.length !== owed || mulligans > MAX_SENT_MULLIGANS) return { ...current, lost: true };
  return { ...current, bottom };
}

/** The workspace keeps hands up to six mulligans (keeping one card). */
const MAX_SENT_MULLIGANS = 6;
/** The workspace files games 1 to 3 of a match. */
export const MAX_FILED_GAME = 3;

/** Tries to send a hand before giving up on it. */
export const MAX_SEND_TRIES = 4;

const storageKey = (key: string) => `tt-opening:${key}`;
/**
 * This page's copy of the captures, always the newest. Session storage only carries them across
 * a reload; when it is off or full, this copy still carries them for the life of the page.
 */
const inPage = new Map<string, Record<number, OpeningCapture>>();

function load(key: string): Record<number, OpeningCapture> {
  const mine = inPage.get(key);
  if (mine) return { ...mine };
  // Nothing on this page yet: after a reload, session storage holds what the page had.
  try {
    const raw = sessionStorage.getItem(storageKey(key));
    if (raw != null) {
      const v = JSON.parse(raw);
      if (v && typeof v === "object") {
        inPage.set(key, v);
        return { ...v };
      }
    }
  } catch {
    // Storage off or unreadable: nothing carried over.
  }
  return {};
}

function save(key: string, all: Record<number, OpeningCapture>) {
  inPage.set(key, all);
  try {
    sessionStorage.setItem(storageKey(key), JSON.stringify(all));
  } catch {
    // Storage full or off: this page's copy keeps the capture. An older stored copy would come
    // back after a reload as if it were current (a seven short, or not yet sent), so drop it.
    try {
      sessionStorage.removeItem(storageKey(key));
    } catch {
      // Nothing more to do.
    }
  }
}

/** For tests: forget this page's copy. */
export function forgetOpeningCaptures() {
  inPage.clear();
}

/** The workspace key for this match when it is a team game on our server, else null. */
export function useOpeningKey(): string | null {
  const online = useGameStore((s) => s.gameMode === "online");
  // Until the server assigns the seat, "me" may be the wrong seat.
  const seated = useMultiplayerStore((s) => s.activePlayerId != null);
  return online && seated ? gameNotesKey() : null;
}

function namesOf(ids: ObjectId[] | undefined, objects: Record<ObjectId, GameObject> | undefined): string[] {
  if (!ids || !objects) return [];
  return ids.map((id) => objects[id]?.name ?? "");
}

export function putOpeningHand(body: Record<string, unknown>, keepalive = false) {
  return fetch("/api/auth/opening-hands", {
    method: "PUT",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    keepalive,
  });
}

/**
 * Watch this player's opening hand and send it once it is kept. Runs for the whole game; it
 * does nothing outside team games.
 */
export function useOpeningHandCapture(): void {
  const key = useOpeningKey();
  const me = usePlayerId();
  const waitingFor = useGameStore((s) => s.waitingFor);
  const game = useGameStore((s) => s.gameState?.game_number ?? 1);
  const handIds = useGameStore((s) => s.gameState?.players[me]?.hand);
  const objects = useGameStore((s) => s.gameState?.objects);
  const sending = useRef(false);
  /** Games whose mulligan decision this page showed. */
  const sawDecision = useRef(new Set<number>());

  useEffect(() => {
    if (!key || game > MAX_FILED_GAME) return;
    const names = namesOf(handIds, objects);
    // Every card in the player's own hand has a name; a blank or hidden one means a wrong read.
    if (names.some((n) => !n || n === HIDDEN_CARD_NAME)) return;
    const view = openingView(waitingFor, me, names, sawDecision.current.has(game));
    if (view?.kind === "decide") sawDecision.current.add(game);
    const all = load(key);
    const prev = all[game];
    const next = stepCapture(prev, game, view);
    if (!next) return;
    if (next !== prev) {
      all[game] = next;
      save(key, all);
    }
    if (!next.bottom || next.sent || (next.tries ?? 0) >= MAX_SEND_TRIES || sending.current) return;
    sending.current = true;
    const settle = (sent: boolean) => {
      const now = load(key);
      const c = now[game];
      if (c) save(key, { ...now, [game]: sent ? { ...c, sent: true } : { ...c, tries: (c.tries ?? 0) + 1 } });
    };
    putOpeningHand({ key, game, mulligans: next.from, seen: next.seen, bottom: next.bottom })
      // A refusal won't change on a retry; a server or network failure is tried again on a
      // later update of the game, up to MAX_SEND_TRIES times.
      .then((r) => settle(r.status < 500))
      .catch(() => settle(false))
      .finally(() => {
        sending.current = false;
      });
  }, [key, me, game, waitingFor, handIds, objects]);
}

export interface TableHandRow {
  game: number;
  mulligans: number;
  seen: string[][];
  bottom: string[];
  note: string;
  later: boolean;
  dismissed: boolean;
  filed: boolean;
}

const SAVE_DELAY_MS = 800;

/**
 * This player's mulligan note for one game, read from the workspace and saved as they type.
 * `row` is what the workspace holds for the game, including the hand once it was sent.
 */
export function useMulliganNote(key: string, game: number) {
  const [row, setRow] = useState<TableHandRow | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [note, setNote] = useState("");
  const [status, setStatus] = useState<"" | "saving" | "saved" | "failed">("");
  const touched = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pending = useRef<Record<string, unknown> | null>(null);
  /** Only the newest save's answer counts: an older one can arrive after it. */
  const seq = useRef(0);

  useEffect(() => {
    let live = true;
    fetch(`/api/auth/opening-hands?key=${encodeURIComponent(key)}`, { credentials: "same-origin", headers: { accept: "application/json" } })
      .then((r) => (r.ok ? r.json() : []))
      .then((rows: TableHandRow[]) => {
        if (!live || !Array.isArray(rows)) return;
        const mine = rows.find((r) => r.game === game) ?? null;
        setRow(mine);
        if (mine && !touched.current) setNote(mine.note);
      })
      .catch(() => {})
      .finally(() => live && setLoaded(true));
    return () => {
      live = false;
    };
  }, [key, game]);

  const send = (body: Record<string, unknown>) => {
    const mine = ++seq.current;
    setStatus("saving");
    return putOpeningHand({ key, game, ...body })
      .then(async (r) => {
        const saved = r.ok ? ((await r.json()) as TableHandRow) : null;
        if (mine !== seq.current) return;
        setStatus(saved ? "saved" : "failed");
        if (saved) setRow(saved);
      })
      .catch(() => mine === seq.current && setStatus("failed"));
  };
  const write = (next: string) => {
    touched.current = true;
    setNote(next);
    clearTimeout(timer.current);
    setStatus("saving");
    pending.current = { note: next };
    timer.current = setTimeout(() => {
      const body = pending.current;
      pending.current = null;
      if (body) void send(body);
    }, SAVE_DELAY_MS);
  };
  useEffect(
    () => () => {
      clearTimeout(timer.current);
      const body = pending.current;
      if (body) void putOpeningHand({ key, game, ...body }, true).catch(() => {});
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps -- unmount only
    [],
  );
  return { row, loaded, note, write, status, mark: (flags: { later?: boolean; dismissed?: boolean }) => send(flags) };
}
