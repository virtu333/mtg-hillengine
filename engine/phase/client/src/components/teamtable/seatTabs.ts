import { useCallback, useEffect, useRef, useState } from "react";

/**
 * Team builds: one seat is live in one tab. The saved seat is shared by every
 * tab of this browser, so opening the game a second time (a duplicated tab,
 * the workspace's Rejoin link) takes the seat on the server, which then sends
 * the first tab nothing more. The server does not tell the first tab, so the
 * tabs tell each other: a tab that is given a seat says so, and any other tab
 * that held that seat stops showing a board that no longer updates.
 *
 * The tabs cannot see the order the server attached them in. When two tabs
 * are given the same seat within a few seconds (a restored browser session),
 * the one that said so last keeps it and loads again, so the server's last
 * word is that tab's.
 *
 * Only tabs of one browser hear each other. A seat taken from another browser
 * or device is not announced here.
 */
const CHANNEL = "tt-seat-tabs";
/** Two tabs given a seat closer together than this may be attached in either order. */
const UNSURE_MS = 5_000;
/** A tab that must make sure waits this long, in case a later tab takes the seat anyway. */
const RETAKE_DELAY_MS = 300;

interface SeatTaken {
  seat: string;
  tab: string;
  /** When the tab was given the seat (the tabs of one browser share a clock). */
  at: number;
}

function isSeatTaken(data: unknown): data is SeatTaken {
  if (typeof data !== "object" || data === null) return false;
  const note = data as Record<string, unknown>;
  return typeof note.seat === "string" && typeof note.tab === "string" && typeof note.at === "number";
}

function newTabId(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

/** Whether `a` was given the seat after `b`. */
function after(a: { at: number; tab: string }, b: { at: number; tab: string }): boolean {
  return a.at > b.at || (a.at === b.at && a.tab > b.tab);
}

/** The seat's name between tabs: the server's game code and the seat number. */
export function seatTabKey(gameCode: string, playerId: number): string {
  return `${gameCode.toUpperCase()}:${playerId}`;
}

/** The host's place in a game that waits for its opponent (no seat number yet). */
export function waitingTabKey(gameCode: string): string {
  return `${gameCode.toUpperCase()}:waiting`;
}

function reloadPage(): void {
  window.location.reload();
}

/**
 * `announce(seat)` when this tab is given a seat (at the start and after every
 * reconnect). `elsewhere` turns true when another tab is given the same seat
 * afterwards; it stays true for `page` (the game this page shows) until the
 * page is loaded again. `retake` makes sure this tab is the one the server
 * holds the seat for.
 */
export function useSeatTabs(
  page: string | undefined,
  retake: () => void = reloadPage,
): { elsewhere: boolean; announce: (seat: string) => void } {
  const [lostOn, setLostOn] = useState<string | null>(null);
  const shown = useRef(page);
  const mine = useRef<SeatTaken | null>(null);
  const heard = useRef(new Map<string, SeatTaken>());
  const tab = useRef<string | null>(null);
  const channel = useRef<BroadcastChannel | null>(null);
  const retakeTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const retakeNow = useRef(retake);

  useEffect(() => {
    retakeNow.current = retake;
  }, [retake]);

  // Another game in this tab starts with no seat.
  useEffect(() => {
    shown.current = page;
    mine.current = null;
  }, [page]);

  const stopRetake = useCallback(() => {
    if (retakeTimer.current !== null) clearTimeout(retakeTimer.current);
    retakeTimer.current = null;
  }, []);

  const makeSure = useCallback(() => {
    if (retakeTimer.current !== null) return;
    retakeTimer.current = setTimeout(() => {
      retakeTimer.current = null;
      if (mine.current !== null) retakeNow.current();
    }, RETAKE_DELAY_MS);
  }, []);

  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const opened = new BroadcastChannel(CHANNEL);
    channel.current = opened;
    tab.current = newTabId();
    opened.onmessage = (event: MessageEvent<unknown>) => {
      const note = event.data;
      if (!isSeatTaken(note) || note.tab === tab.current) return;
      const last = heard.current.get(note.seat);
      if (!last || after(note, last)) heard.current.set(note.seat, note);
      const held = mine.current;
      if (held === null || note.seat !== held.seat) return;
      if (after(note, held)) {
        mine.current = null;
        stopRetake();
        setLostOn(shown.current ?? "");
      } else {
        // Said before this tab's own word but heard after it: the two crossed.
        makeSure();
      }
    };
    return () => {
      channel.current = null;
      opened.close();
      stopRetake();
    };
  }, [makeSure, stopRetake]);

  const announce = useCallback((seat: string) => {
    if (!tab.current) return;
    const note: SeatTaken = { seat, tab: tab.current, at: Date.now() };
    mine.current = note;
    channel.current?.postMessage(note);
    const other = heard.current.get(seat);
    if (other && note.at - other.at < UNSURE_MS) makeSure();
  }, [makeSure]);

  return { elsewhere: lostOn !== null && lostOn === (page ?? ""), announce };
}
