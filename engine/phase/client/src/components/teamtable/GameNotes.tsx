import { useEffect, useRef, useState } from "react";

import { WebSocketAdapter } from "../../adapter/ws-adapter.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";

/** The workspace's loss reasons (workspace/shared/model.ts LOSS_REASONS); the workspace checks them. */
const LOSS_REASONS = ["Matchup", "Correct lines", "Sideboarding", "Op deck familiarity", "Mana utilization", "Mulligans and draws"];
/** What players see for a stored reason (workspace LOSS_REASON_LABELS). */
const LOSS_REASON_LABELS: Record<string, string> = { "Correct lines": "Play mistakes", "Op deck familiarity": "Didn't know their deck", "Mana utilization": "Mana use" };
const SAVE_DELAY_MS = 800;
/** Waits before reading the saved note again after a failed read (a deploy's 502s pass in seconds); the last repeats. */
const LOAD_RETRY_MS = [3000, 10000, 30000];
/** How long a read of the saved note may take before it is tried again. */
const READ_TIMEOUT_MS = 8000;
/** How long a save may take before it counts as failed (and is tried again). */
const SAVE_TIMEOUT_MS = 10000;

/**
 * The workspace's key for this match: game code and server generation, the
 * engine's record id without its seed. Only a server game behind the team
 * workspace's sign-in has one; elsewhere there's nowhere to save notes.
 */
export function gameNotesKey(): string | null {
  if (!teamProfileName()) return null;
  // A server game with players (not a bot game, which the desktop app also
  // runs through a socket, and not spectating).
  const { adapter, gameMode } = useGameStore.getState();
  if (gameMode !== "online") return null;
  // This page's own server game. The session saved in storage is shared by
  // every tab and outlives the match (bot games, a newer match in another
  // tab), so it must not decide where this page's notes go.
  const own = adapter instanceof WebSocketAdapter ? adapter.nativeSession : null;
  if (own) {
    const key = `${own.fullKey.game_code}-${own.fullKey.generation}`;
    rememberPageKey(key);
    return key;
  }
  // Reloading a finished match brings back only its result, with no session
  // running here: use the key this tab had for this page.
  return pageKey();
}

/** The notes key per page address, kept per tab (sessionStorage survives a reload, not other tabs). */
const PAGE_KEY_PREFIX = "phase-notes-key:";
function rememberPageKey(key: string): void {
  try {
    sessionStorage.setItem(PAGE_KEY_PREFIX + window.location.pathname, key);
  } catch {
    // Storage blocked: a reload loses the notes box, nothing else.
  }
}
function pageKey(): string | null {
  try {
    return sessionStorage.getItem(PAGE_KEY_PREFIX + window.location.pathname);
  } catch {
    return null;
  }
}

interface GameNotesProps {
  matchKey: string;
  game: number;
  lost: boolean;
}

type SaveStatus = "" | "saving" | "saved" | "failed" | "signin";

/** Orders this page's saves and reads of notes: a read asked after a save was answered already has it. */
let clock = 0;

/**
 * What this page last wrote for each game. The notes box remounts when the
 * player presses Ready in sideboarding; the saved copy it reads then can be
 * older than the save that just left, so this page's own text wins while it
 * is unsent or was answered after the read was asked (`acked`).
 * `unsent` stays until a save of it succeeds: a box that closed before its
 * text went (or after a failed save) sends it when it closes, and again from
 * the next box.
 */
const written = new Map<string, { note?: string; reason?: string; unsent?: boolean; acked?: number }>();

/** A save of `body` succeeded: what this page wrote is sent, unless it changed since. */
function markSent(body: string): void {
  const sent = JSON.parse(body) as { key: string; game: number; note?: string; lossReason?: string };
  const id = `${sent.key}#${sent.game}`;
  const ours = written.get(id);
  if (!ours?.unsent) return;
  if ((ours.note === undefined || ours.note === sent.note) && (ours.reason === undefined || ours.reason === sent.lossReason)) {
    written.set(id, { ...ours, unsent: false, acked: ++clock });
  }
}

/** The box showing each game's notes, told how that game's saves went. */
const shown = new Map<string, (status: SaveStatus) => void>();

/**
 * The save in flight for each game, and the newest body waiting behind it.
 * One save per game at a time, whichever box sent it (Ready remounts the box),
 * so an older save can't land after a newer one.
 */
const inFlight = new Map<string, { next: string | null; keepalive: boolean }>();

/** Save `body` once the game's save in flight (if any) is answered. */
function putNotes(id: string, body: string, keepalive: boolean): void {
  const busy = inFlight.get(id);
  if (busy) {
    busy.next = body;
    busy.keepalive ||= keepalive;
    return;
  }
  const slot: { next: string | null; keepalive: boolean } = { next: null, keepalive: false };
  inFlight.set(id, slot);
  void saved(id, body, sendNotes(body, keepalive)).finally(() => {
    inFlight.delete(id);
    if (slot.next) putNotes(id, slot.next, slot.keepalive);
  });
}

/** Save `body` now, past any save in flight: the page is going away. */
function putNotesNow(id: string, body: string): void {
  void saved(id, body, sendNotes(body, true));
}

function sendNotes(body: string, keepalive: boolean): Promise<Response> {
  const abort = new AbortController();
  const request = fetch("/api/auth/game-notes", {
    method: "PUT",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body,
    keepalive,
    signal: abort.signal,
  });
  return within(request, SAVE_TIMEOUT_MS, abort);
}

/** Tells the box on screen how a save went. */
function saved(id: string, body: string, request: Promise<Response>): Promise<void> {
  return request.then(
    (r) => {
      if (!r.ok) {
        shown.get(id)?.(r.status === 401 ? "signin" : "failed");
        return;
      }
      markSent(body);
      // Saved only once everything this page wrote is in: a newer edit can be
      // waiting behind this save.
      shown.get(id)?.(written.get(id)?.unsent ? "saving" : "saved");
    },
    () => shown.get(id)?.("failed"),
  );
}

/** `request`, or a rejection after `ms` (aborting it): a request that never answers must not hold things up. */
function within<T>(request: Promise<T>, ms: number, abort: AbortController): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      abort.abort();
      reject(new Error("timed out"));
    }, ms);
  });
  return Promise.race([request, timeout]).finally(() => clearTimeout(timer));
}

/** The workspace's answer to a read when the session has signed out. */
class SignedOut extends Error {}

/**
 * Notes on one game, and why you lost it, saved to the workspace as you type.
 * The workspace files them on the match's game once the match is reported.
 */
export function GameNotes(props: GameNotesProps) {
  // One box per game: its reads, saves and the send when it closes belong to that game.
  return <GameNotesBox key={`${props.matchKey}#${props.game}`} {...props} />;
}

function GameNotesBox({ matchKey, game, lost }: GameNotesProps) {
  const id = `${matchKey}#${game}`;
  const [note, setNote] = useState(() => written.get(id)?.note ?? "");
  const [reason, setReason] = useState(() => written.get(id)?.reason ?? "");
  const [status, setStatus] = useState<SaveStatus>("");
  // The saved copy is read ("ok"): until then the note box takes no typing, so
  // a note can't replace one the player hasn't seen (a slow read or a failed one).
  const [readState, setReadState] = useState<"loading" | "failed" | "signin" | "ok">("loading");
  const readOk = readState === "ok";
  // Nothing is sent until the saved copy is in or can't be read. A reason
  // picked before then wins over the saved one.
  const loaded = useRef(false);
  // Whether the saved copy was read. Until it is, a save sends only what this
  // page wrote, and the workspace keeps the rest as it is.
  const read = useRef(false);
  const edited = useRef({ note: false, reason: false });
  const current = useRef({ note: written.get(id)?.note ?? "", reason: written.get(id)?.reason ?? "" });
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // The save still waiting for its delay; sent at once if the screen goes away.
  const pending = useRef<string | null>(null);
  // After a failed save, what this page wrote is sent again on a timer.
  const saveRetry = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const saveFailures = useRef(0);
  // What a save sends now. The note goes once the saved copy is read, or when
  // this page wrote one (only possible after a read); the reason goes once
  // read, or when picked here. The workspace keeps a field a save leaves out.
  // The reason is sent as it stands even when this screen doesn't think the
  // game was lost: a save never clears a reason recorded earlier. The
  // workspace files a reason only for the player who lost the game.
  const saveBody = (): string | null => {
    const ours = written.get(id);
    const withNote = read.current || ours?.note !== undefined;
    const withReason = read.current || ours?.reason !== undefined;
    if (!withNote && !withReason) return null;
    return JSON.stringify({
      key: matchKey,
      game,
      ...(withNote ? { note: current.current.note } : {}),
      ...(withReason ? { lossReason: current.current.reason } : {}),
    });
  };
  const schedule = () => {
    clearTimeout(timer.current);
    clearTimeout(saveRetry.current);
    const body = saveBody();
    pending.current = body;
    if (!body) return;
    setStatus("saving");
    timer.current = setTimeout(() => {
      pending.current = null;
      putNotes(id, body, false);
    }, SAVE_DELAY_MS);
  };
  const edit = (field: "note" | "reason", value: string) => {
    if (field === "note" && !read.current) return;
    edited.current[field] = true;
    current.current = { ...current.current, [field]: value };
    written.set(id, { ...written.get(id), [field]: value, unsent: true });
    if (field === "note") setNote(value);
    else setReason(value);
    if (loaded.current) schedule();
    else setStatus("saving");
  };

  // Pick up what this player already wrote for this game (the screen can reopen).
  useEffect(() => {
    let live = true;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let abort: AbortController | undefined;
    loaded.current = false;
    read.current = false;
    setReadState("loading");
    // `saved` is the saved copy (undefined: none yet); `ok` is false when it
    // couldn't be read. `askedAt` orders the read against this page's saves.
    const finish = (saved: { note: string; lossReason?: string } | undefined, ok: boolean, askedAt: number) => {
      if (!live) return;
      loaded.current = true;
      read.current = ok;
      // Per field: this mount's edit, else this page's last write if the read
      // can be older than it, else the saved copy.
      const ours = written.get(id);
      const oursWins = !!ours && (ours.unsent || (ours.acked ?? 0) > askedAt);
      const next = {
        note: edited.current.note ? current.current.note : ((oursWins ? ours.note : undefined) ?? saved?.note ?? ours?.note ?? current.current.note),
        reason: edited.current.reason
          ? current.current.reason
          : ((oursWins ? ours.reason : undefined) ?? saved?.lossReason ?? ours?.reason ?? current.current.reason),
      };
      current.current = next;
      setNote(next.note);
      setReason(next.reason);
      // This mount's edits, or text an earlier box showed but never got sent.
      if (edited.current.note || edited.current.reason || ours?.unsent) schedule();
    };
    const load = (attempt: number) => {
      abort = new AbortController();
      const askedAt = ++clock;
      const reading = fetch(`/api/auth/game-notes?key=${encodeURIComponent(matchKey)}`, {
        credentials: "same-origin",
        headers: { accept: "application/json" },
        signal: abort.signal,
      }).then((r) => {
        if (r.status === 401) throw new SignedOut();
        if (!r.ok) throw new Error(`notes read ${r.status}`);
        return r.json() as Promise<unknown>;
      });
      // A read that never answers would keep the box shut: give up on it and try again.
      within(reading, READ_TIMEOUT_MS, abort)
        .then((rows) => {
          if (!Array.isArray(rows)) throw new Error("notes read: not a list");
          if (!live) return;
          setReadState("ok");
          finish((rows as { game: number; note: string; lossReason?: string }[]).find((r) => r.game === game), true, askedAt);
        })
        .catch((err: unknown) => {
          if (!live) return;
          setReadState(err instanceof SignedOut ? "signin" : "failed");
          // A picked reason saves meanwhile; the note waits for the saved copy.
          if (!loaded.current) finish(undefined, false, askedAt);
          retry = setTimeout(() => load(attempt + 1), LOAD_RETRY_MS[Math.min(attempt, LOAD_RETRY_MS.length - 1)]);
        });
    };
    load(0);
    return () => {
      live = false;
      clearTimeout(retry);
      abort?.abort();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- schedule reads refs; reload only for another game
  }, [matchKey, game, id]);

  useEffect(() => {
    // How this game's saves went. After a failure (or a sign-out) what this
    // page wrote goes again on a timer, the newest text by then.
    const report = (next: SaveStatus) => {
      setStatus(next);
      if (next === "failed" || next === "signin") {
        clearTimeout(saveRetry.current);
        const wait = LOAD_RETRY_MS[Math.min(saveFailures.current, LOAD_RETRY_MS.length - 1)];
        saveFailures.current += 1;
        saveRetry.current = setTimeout(() => {
          const body = pending.current ? null : written.get(id)?.unsent ? saveBody() : null;
          if (body) putNotes(id, body, false);
        }, wait);
      } else if (next === "saved") {
        saveFailures.current = 0;
      }
    };
    shown.set(id, report);
    // The page is hidden or closing (a phone may not say which): send what is
    // still to go now, as a request that outlives the page.
    const onHide = (e: Event) => {
      if (e.type === "visibilitychange" && document.visibilityState !== "hidden") return;
      clearTimeout(timer.current);
      const body = pending.current ?? (written.get(id)?.unsent ? saveBody() : null);
      pending.current = null;
      if (body) putNotesNow(id, body);
    };
    window.addEventListener("pagehide", onHide);
    document.addEventListener("visibilitychange", onHide);
    return () => {
      window.removeEventListener("pagehide", onHide);
      document.removeEventListener("visibilitychange", onHide);
      if (shown.get(id) === report) shown.delete(id);
      clearTimeout(timer.current);
      clearTimeout(saveRetry.current);
      // The save waiting for its delay, or what this page wrote and couldn't
      // send yet (a reason picked before the read, a failed save).
      const body = pending.current ?? (written.get(id)?.unsent ? saveBody() : null);
      pending.current = null;
      if (body) putNotes(id, body, true);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- reads refs; mount and unmount only
  }, []);

  const statusLine =
    status === "signin" || readState === "signin"
      ? "Sign in to the workspace to save notes."
      : status === "failed"
        ? "Couldn't save. Trying again…"
        : readState === "loading"
          ? "Loading your saved note…"
          : readState === "failed"
            ? "Couldn't load your saved note. Trying again…"
            : status === "saving"
              ? "Saving…"
              : status === "saved"
                ? "Saved to the workspace"
                : "";
  const bad = status === "failed" || status === "signin" || readState === "failed" || readState === "signin";

  return (
    <div className="tt-notes">
      <label>
        <span>Notes on game {game}</span>
        <textarea
          rows={4}
          maxLength={2000}
          value={note}
          readOnly={!readOk}
          aria-busy={!readOk}
          placeholder={readOk ? "Keeps, key turns, what you'd board differently" : undefined}
          onChange={(e) => edit("note", e.target.value)}
        />
      </label>
      {lost && (
        <div className="tt-notes-tags">
          <span>Why you lost</span>
          <div role="group" aria-label="Why you lost">
            {LOSS_REASONS.map((r) => (
              <button
                key={r}
                type="button"
                className={r === reason ? "on" : ""}
                aria-pressed={r === reason}
                onClick={() => edit("reason", r === reason ? "" : r)}
              >
                {LOSS_REASON_LABELS[r] ?? r}
              </button>
            ))}
          </div>
        </div>
      )}
      <span className={`tt-notes-status${bad ? " bad" : ""}`} aria-live="polite">
        {statusLine}
      </span>
    </div>
  );
}
