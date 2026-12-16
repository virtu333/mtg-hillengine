import { useEffect, useRef, useState } from "react";

import { WebSocketAdapter } from "../../adapter/ws-adapter.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";
import { MulliganNotes } from "./MulliganNotes.tsx";

/** The workspace's loss reasons (workspace/shared/model.ts LOSS_REASONS); the workspace checks them. */
const LOSS_REASONS = ["Matchup", "Correct lines", "Sideboarding", "Op deck familiarity", "Mana utilization", "Mulligans and draws"];
/** What players see for a stored reason (workspace LOSS_REASON_LABELS). */
const LOSS_REASON_LABELS: Record<string, string> = { "Correct lines": "Play mistakes", "Op deck familiarity": "Didn't know their deck", "Mana utilization": "Mana use" };
const SAVE_DELAY_MS = 800;
/** Waits before trying a failed read or save again (a deploy's 502s pass in seconds); the last repeats. */
const RETRY_MS = [3000, 10000, 30000];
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

type SaveStatus = "" | "saving" | "saved" | "failed" | "signin" | "refused";
type Field = "note" | "reason";
const FIELDS: Field[] = ["note", "reason"];

/** One field this page wrote: its text, its version, the version the workspace confirmed, and when (`clock`). */
interface Written {
  value: string;
  version: number;
  saved: number;
  savedAt: number;
}

/**
 * What this page wrote for one game, and its saves. It outlives the notes box,
 * which remounts when the player presses Ready in sideboarding. A save sends
 * only the fields still unsent (the workspace keeps a field a save leaves
 * out), one save per game at a time; text written meanwhile goes once the
 * save in flight is answered, so an older save can't land after a newer one.
 */
interface Outbox {
  key: string;
  game: number;
  note?: Written;
  reason?: Written;
  /** Saves out for this game, a copy sent on page hide included: the next save waits until none is. */
  inFlight: number;
  /** The failure of the last save that counted, held until nothing is in flight. */
  failure: number | null;
  /** The delay after an edit, or the wait before trying a failed save again. */
  timer?: ReturnType<typeof setTimeout>;
  failures: number;
  status: SaveStatus;
}

/** Orders this page's saves and reads: a read asked after a save was confirmed already has it. */
let clock = 0;
const outboxes = new Map<string, Outbox>();
/** The box showing each game's notes, told how that game's saves go. */
const shown = new Map<string, (status: SaveStatus) => void>();

function outboxFor(key: string, game: number): Outbox {
  const id = `${key}#${game}`;
  let o = outboxes.get(id);
  if (!o) {
    o = { key, game, inFlight: 0, failure: null, failures: 0, status: "" };
    outboxes.set(id, o);
  }
  return o;
}

function unsent(o: Outbox): boolean {
  return FIELDS.some((f) => {
    const w = o[f];
    return !!w && w.version > w.saved;
  });
}

function report(o: Outbox, status: SaveStatus): void {
  o.status = status;
  shown.get(`${o.key}#${o.game}`)?.(status);
}

/** The player changed a field: save it after a short delay (typing goes on). */
function write(o: Outbox, field: Field, value: string): void {
  const w = o[field];
  o[field] = { value, version: (w?.version ?? 0) + 1, saved: w?.saved ?? 0, savedAt: w?.savedAt ?? 0 };
  listenForHide();
  report(o, "saving");
  clearTimeout(o.timer);
  o.timer = setTimeout(() => flush(o, false), SAVE_DELAY_MS);
}

/** The unsent fields as a save, with the versions it carries. */
function unsentSave(o: Outbox): { body: string; versions: Partial<Record<Field, number>> } | null {
  const versions: Partial<Record<Field, number>> = {};
  const fields: { note?: string; lossReason?: string } = {};
  if (o.note && o.note.version > o.note.saved) {
    versions.note = o.note.version;
    fields.note = o.note.value;
  }
  if (o.reason && o.reason.version > o.reason.saved) {
    versions.reason = o.reason.version;
    fields.lossReason = o.reason.value;
  }
  if (versions.note === undefined && versions.reason === undefined) return null;
  return { body: JSON.stringify({ key: o.key, game: o.game, ...fields }), versions };
}

/** Save what is unsent now, unless a save is in flight: its answer sends the rest. */
function flush(o: Outbox, keepalive: boolean): void {
  clearTimeout(o.timer);
  o.timer = undefined;
  if (o.inFlight > 0) return;
  const save = unsentSave(o);
  if (!save) return;
  send(o, save, keepalive, true);
}

/**
 * Send `save`. Only a save that `counts` confirms the versions it carries:
 * nothing else was in flight when it left, so no older save can land after it.
 */
function send(o: Outbox, save: { body: string; versions: Partial<Record<Field, number>> }, keepalive: boolean, counts: boolean): void {
  o.inFlight += 1;
  void sendNotes(save.body, keepalive)
    .then(
      (r) => (r.ok ? null : r.status),
      () => 0,
    )
    .then((failure) => {
      o.inFlight -= 1;
      if (counts && failure === null) {
        o.failures = 0;
        o.failure = null;
        const at = ++clock;
        for (const f of FIELDS) {
          const w = o[f];
          const v = save.versions[f];
          if (w && v !== undefined && v > w.saved) {
            w.saved = v;
            w.savedAt = at;
          }
        }
      } else if (counts && failure !== null) {
        if (refuses(failure)) {
          // Trying again won't help, and the refused text mustn't hold up
          // later saves (a reason picked next): it counts as settled.
          for (const f of FIELDS) {
            const w = o[f];
            const v = save.versions[f];
            if (w && v !== undefined && v > w.saved) w.saved = v;
          }
          report(o, "refused");
        }
        o.failure = failure;
      }
      if (o.inFlight > 0) return;
      const failed = o.failure;
      o.failure = null;
      if (!unsent(o)) {
        if (failed === null || !refuses(failed)) report(o, "saved");
      } else if (failed === null || refuses(failed)) {
        flush(o, false); // written while this save was out
      } else {
        retryLater(o, failed);
      }
    });
}

/** A refusal other than a sign-out, a timeout or a busy server: trying again won't change it. */
function refuses(status: number): boolean {
  return status >= 400 && status < 500 && status !== 401 && status !== 408 && status !== 429;
}

/** A failed save goes again on a timer (3 s, 10 s, then every 30 s) while the page is open, box or not. */
function retryLater(o: Outbox, status: number): void {
  report(o, status === 401 ? "signin" : "failed");
  const wait = RETRY_MS[Math.min(o.failures, RETRY_MS.length - 1)];
  o.failures += 1;
  clearTimeout(o.timer);
  o.timer = setTimeout(() => flush(o, false), wait);
}

/** The page is hidden or closing (a phone may not say which): send what is unsent now. */
function sendBeforeHide(o: Outbox): void {
  if (o.inFlight === 0) {
    flush(o, true);
    return;
  }
  // A save is in flight. Send the latest now too (the page may not come
  // back), but that copy counts for nothing: it could land before the older
  // save, so the latest goes again once both are answered.
  clearTimeout(o.timer);
  o.timer = undefined;
  const save = unsentSave(o);
  if (save) send(o, save, true, false);
}

let listening = false;
function listenForHide(): void {
  if (listening) return;
  listening = true;
  const onHide = (e: Event) => {
    if (e.type === "visibilitychange" && document.visibilityState !== "hidden") return;
    for (const o of outboxes.values()) sendBeforeHide(o);
  };
  window.addEventListener("pagehide", onHide);
  document.addEventListener("visibilitychange", onHide);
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
  // One box per game: its read and what it shows belong to that game.
  return <GameNotesBox key={`${props.matchKey}#${props.game}`} {...props} />;
}

function GameNotesBox({ matchKey, game, lost }: GameNotesProps) {
  const id = `${matchKey}#${game}`;
  const [note, setNote] = useState(() => outboxes.get(id)?.note?.value ?? "");
  const [reason, setReason] = useState(() => outboxes.get(id)?.reason?.value ?? "");
  const [status, setStatus] = useState<SaveStatus>(() => outboxes.get(id)?.status ?? "");
  // The saved copy is read ("ok"): until then the note box takes no typing, so
  // a note can't replace one the player hasn't seen (a slow read or a failed
  // one). A loss reason can be picked at once; it saves on its own.
  const [readState, setReadState] = useState<"loading" | "failed" | "signin" | "ok">("loading");
  const readOk = readState === "ok";
  const read = useRef(false);
  const signedOut = useRef(false);
  // Reads the saved copy again now (a save just worked after a sign-out).
  const readAgain = useRef<() => void>(() => {});

  const edit = (field: Field, value: string) => {
    if (field === "note" && !read.current) return;
    if (field === "note") setNote(value);
    else setReason(value);
    write(outboxFor(matchKey, game), field, value);
  };

  // Pick up what this player already wrote for this game (the screen can reopen).
  useEffect(() => {
    let live = true;
    let reading = false;
    let attempt = 0;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let abort: AbortController | undefined;
    read.current = false;
    setReadState("loading");
    const load = () => {
      reading = true;
      abort = new AbortController();
      const askedAt = ++clock;
      const request = fetch(`/api/auth/game-notes?key=${encodeURIComponent(matchKey)}`, {
        credentials: "same-origin",
        headers: { accept: "application/json" },
        signal: abort.signal,
      }).then((r) => {
        if (r.status === 401) throw new SignedOut();
        if (!r.ok) throw new Error(`notes read ${r.status}`);
        return r.json() as Promise<unknown>;
      });
      // A read that never answers would keep the box shut: give up on it and try again.
      within(request, READ_TIMEOUT_MS, abort)
        .then((rows) => {
          if (!Array.isArray(rows)) throw new Error("notes read: not a list");
          if (!live) return;
          reading = false;
          const saved = (rows as { game: number; note: string; lossReason?: string }[]).find((r) => r.game === game);
          // Per field, this page's text while it is unsent or was confirmed
          // after this read was asked (the read can be older); else the saved copy.
          const o = outboxes.get(id);
          // With no saved row, this page's confirmed text (the row may not be there yet).
          const pick = (w: Written | undefined, savedValue: string | undefined) =>
            w && (w.version > w.saved || w.savedAt > askedAt) ? w.value : saved ? (savedValue ?? "") : (w?.value ?? "");
          setNote(pick(o?.note, saved?.note));
          setReason(pick(o?.reason, saved?.lossReason));
          read.current = true;
          signedOut.current = false;
          setReadState("ok");
        })
        .catch((err: unknown) => {
          if (!live) return;
          reading = false;
          signedOut.current = err instanceof SignedOut;
          setReadState(signedOut.current ? "signin" : "failed");
          retry = setTimeout(load, RETRY_MS[Math.min(attempt, RETRY_MS.length - 1)]);
          attempt += 1;
        });
    };
    readAgain.current = () => {
      if (reading || read.current) return;
      clearTimeout(retry);
      load();
    };
    load();
    return () => {
      live = false;
      clearTimeout(retry);
      abort?.abort();
    };
  }, [matchKey, game, id]);

  useEffect(() => {
    const listener = (next: SaveStatus) => {
      setStatus(next);
      if (next === "saved" && signedOut.current) readAgain.current();
    };
    shown.set(id, listener);
    // A save answered between this box's first render and now reported to no box.
    setStatus(outboxes.get(id)?.status ?? "");
    // Text an earlier box couldn't send goes now.
    const o = outboxes.get(id);
    if (o && unsent(o)) flush(o, false);
    return () => {
      if (shown.get(id) === listener) shown.delete(id);
      // The box is closing (Ready, the next game): what is unsent goes now,
      // as a request that outlives the page.
      const left = outboxes.get(id);
      if (left && unsent(left)) flush(left, true);
    };
  }, [id]);

  const statusLine =
    status === "signin" || readState === "signin"
      ? "Sign in to the workspace to save notes."
      : status === "refused"
        ? "Couldn't save this note."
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
  const bad = status === "failed" || status === "signin" || status === "refused" || readState === "failed" || readState === "signin";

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
      <MulliganNotes matchKey={matchKey} game={game} />
    </div>
  );
}
