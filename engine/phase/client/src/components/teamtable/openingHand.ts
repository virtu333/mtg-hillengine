import { useEffect, useRef } from "react";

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
  // The game ended (a concession during the opening, say) or the match is between games: no
  // hand was kept here, whatever the player holds.
  if (waitingFor.type === "GameOver" || waitingFor.type === "BetweenGamesSideboard" || waitingFor.type === "BetweenGamesChoosePlayDraw") return null;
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

/** Whether a send that got this status should be tried again: everything but a success or a
 * refusal of the hand itself. */
function retryable(status: number): boolean {
  if (status >= 200 && status < 300) return false;
  return status >= 500 || status === 401 || status === 403 || status === 408 || status === 429;
}
/** A send that hasn't answered by then counts as failed, so it can't hold up the next try. */
export const SEND_TIMEOUT_MS = 15000;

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

/** The send's status, or a rejection when it failed or didn't answer in time. */
function putOpeningHand(body: Record<string, unknown>): Promise<number> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), SEND_TIMEOUT_MS);
  return fetch("/api/auth/opening-hands", {
    method: "PUT",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    signal: abort.signal,
  })
    .then((r) => r.status)
    .finally(() => clearTimeout(timer));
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
  /** Games whose hand is being sent: each game's send waits only on its own. */
  const sending = useRef(new Set<number>());
  /** Games whose mulligan decision this page showed. */
  const sawDecision = useRef(new Set<number>());

  useEffect(() => {
    if (!key) return;
    const all = load(key);
    const names = namesOf(handIds, objects);
    // Every card in the player's own hand has a name; a blank or hidden one means a wrong read.
    if (game <= MAX_FILED_GAME && !names.some((n) => !n || n === HIDDEN_CARD_NAME)) {
      const view = openingView(waitingFor, me, names, sawDecision.current.has(game));
      if (view?.kind === "decide") sawDecision.current.add(game);
      const prev = all[game];
      const next = stepCapture(prev, game, view);
      if (next && next !== prev) {
        all[game] = next;
        save(key, all);
      }
    }
    // Send every hand that is ready, an earlier game's that failed included. Each game waits
    // only on its own send.
    for (const capture of Object.values(all)) {
      const g = capture.game;
      if (!capture.bottom || capture.sent || (capture.tries ?? 0) >= MAX_SEND_TRIES || sending.current.has(g)) continue;
      sending.current.add(g);
      const settle = (sent: boolean) => {
        const now = load(key);
        const c = now[g];
        if (c) save(key, { ...now, [g]: sent ? { ...c, sent: true } : { ...c, tries: (c.tries ?? 0) + 1 } });
      };
      putOpeningHand({ key, game: g, mulligans: capture.from, seen: capture.seen, bottom: capture.bottom })
        // A refusal of the hand itself won't change on a retry. A server or network failure, or
        // a sign-in that lapsed (401/403), is tried again on a later update of the game, up to
        // MAX_SEND_TRIES times.
        .then((status) => settle(!retryable(status)))
        .catch(() => settle(false))
        .finally(() => {
          sending.current.delete(g);
        });
    }
  }, [key, me, game, waitingFor, handIds, objects]);
}
