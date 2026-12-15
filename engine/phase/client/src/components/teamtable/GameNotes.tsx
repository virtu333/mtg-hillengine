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

/**
 * What this page last wrote for each game. The notes box remounts when the
 * player presses Ready in sideboarding; the saved copy it reads then can
 * arrive before the save that just left, so this page's own text wins.
 * `unsent` stays until a save of it succeeds: a box that closed before its
 * text went (or after a failed save) sends it when it closes, and again from
 * the next box.
 */
const written = new Map<string, { note?: string; reason?: string; unsent?: boolean }>();

/** A save of `body` succeeded: what this page wrote is sent, unless it changed since. */
function markSent(body: string): void {
  const sent = JSON.parse(body) as { key: string; game: number; note?: string; lossReason?: string };
  const id = `${sent.key}#${sent.game}`;
  const ours = written.get(id);
  if (!ours?.unsent) return;
  if ((ours.note === undefined || ours.note === sent.note) && (ours.reason === undefined || ours.reason === sent.lossReason)) {
    written.set(id, { ...ours, unsent: false });
  }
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
  const [status, setStatus] = useState<"" | "saving" | "saved" | "failed" | "signin">("");
  // The saved copy is read: until then the note box takes no typing, so a note
  // can't replace one the player hasn't seen (a slow read or a failed one).
  const [readOk, setReadOk] = useState(false);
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
  // One save at a time, so an older save can't land after a newer one: the
  // newest body waiting behind it goes next.
  const inFlight = useRef(false);
  const queued = useRef<string | null>(null);
  // The box has closed: what is still to go is sent so it outlives the page.
  const closed = useRef(false);
  const send = (body: string, keepalive = false) =>
    fetch("/api/auth/game-notes", {
      method: "PUT",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body,
      keepalive,
    });
  const flush = (body: string) => {
    if (inFlight.current) {
      queued.current = body;
      return;
    }
    inFlight.current = true;
    send(body, closed.current)
      .then((r) => {
        if (!r.ok) {
          setStatus(r.status === 401 ? "signin" : "failed");
          return;
        }
        markSent(body);
        // Saved only once everything this page wrote is in: a newer edit can
        // be waiting behind this save.
        setStatus(written.get(id)?.unsent ? "saving" : "saved");
      })
      .catch(() => setStatus("failed"))
      .finally(() => {
        inFlight.current = false;
        const next = queued.current;
        queued.current = null;
        if (next) flush(next);
      });
  };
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
    const body = saveBody();
    pending.current = body;
    if (!body) return;
    setStatus("saving");
    timer.current = setTimeout(() => {
      pending.current = null;
      flush(body);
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
    let readTimer: ReturnType<typeof setTimeout> | undefined;
    let abort: AbortController | undefined;
    loaded.current = false;
    read.current = false;
    setReadOk(false);
    // `saved` is the saved copy (undefined: none yet); `ok` is false when it couldn't be read.
    const finish = (saved: { note: string; lossReason?: string } | undefined, ok: boolean) => {
      if (!live) return;
      loaded.current = true;
      read.current = ok;
      setReadOk(ok);
      // Per field: this mount's edit, else this page's last write, else the saved copy.
      const ours = written.get(id);
      const next = {
        note: edited.current.note ? current.current.note : (ours?.note ?? saved?.note ?? current.current.note),
        reason: edited.current.reason ? current.current.reason : (ours?.reason ?? saved?.lossReason ?? current.current.reason),
      };
      current.current = next;
      setNote(next.note);
      setReason(next.reason);
      // This mount's edits, or text an earlier box showed but never got sent.
      if (edited.current.note || edited.current.reason || ours?.unsent) schedule();
    };
    const load = (attempt: number) => {
      abort = new AbortController();
      const signal = abort.signal;
      const reading = fetch(`/api/auth/game-notes?key=${encodeURIComponent(matchKey)}`, {
        credentials: "same-origin",
        headers: { accept: "application/json" },
        signal,
      }).then((r) => {
        if (r.status === 401) throw new SignedOut();
        if (!r.ok) throw new Error(`notes read ${r.status}`);
        return r.json() as Promise<unknown>;
      });
      // A read that never answers would keep the box shut: give up on it and try again.
      const timeout = new Promise<never>((_, reject) => {
        readTimer = setTimeout(() => {
          abort?.abort();
          reject(new Error("notes read timed out"));
        }, READ_TIMEOUT_MS);
      });
      Promise.race([reading, timeout])
        .then((rows) => {
          if (!Array.isArray(rows)) throw new Error("notes read: not a list");
          if (!live) return;
          setStatus((s) => (s === "signin" ? "" : s));
          finish((rows as { game: number; note: string; lossReason?: string }[]).find((r) => r.game === game), true);
        })
        .catch((err: unknown) => {
          if (!live) return;
          if (err instanceof SignedOut) setStatus("signin");
          // A picked reason saves meanwhile; the note waits for the saved copy.
          if (!loaded.current) finish(undefined, false);
          retry = setTimeout(() => load(attempt + 1), LOAD_RETRY_MS[Math.min(attempt, LOAD_RETRY_MS.length - 1)]);
        })
        .finally(() => clearTimeout(readTimer));
    };
    load(0);
    return () => {
      live = false;
      clearTimeout(retry);
      clearTimeout(readTimer);
      abort?.abort();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- schedule reads refs; reload only for another game
  }, [matchKey, game, id]);

  useEffect(() => {
    // The page is closing (or going into the back/forward cache): send what is
    // still to go now, as a request that outlives the page.
    const onPageHide = () => {
      clearTimeout(timer.current);
      const body = pending.current ?? queued.current ?? (written.get(id)?.unsent ? saveBody() : null);
      pending.current = null;
      queued.current = null;
      if (body) void send(body, true).then((r) => r.ok && markSent(body)).catch(() => {});
    };
    window.addEventListener("pagehide", onPageHide);
    return () => {
      window.removeEventListener("pagehide", onPageHide);
      closed.current = true;
      clearTimeout(timer.current);
      // The save waiting for its delay, or what this page wrote and couldn't
      // send yet (a reason picked before the read, a failed save).
      const body = pending.current ?? (written.get(id)?.unsent ? saveBody() : null);
      pending.current = null;
      if (body) flush(body);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- reads refs; mount and unmount only
  }, []);

  const statusLine =
    status === "signin"
      ? "Sign in to the workspace to save notes."
      : status === "failed"
        ? "Couldn't save. Keep this screen open and try again."
        : !readOk
          ? "Loading your saved note…"
          : status === "saving"
            ? "Saving…"
            : status === "saved"
              ? "Saved to the workspace"
              : "";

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
      <span className={`tt-notes-status${status === "failed" || status === "signin" ? " bad" : ""}`} aria-live="polite">
        {statusLine}
      </span>
    </div>
  );
}
