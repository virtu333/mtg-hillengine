import { useEffect, useRef, useState } from "react";

import type { GameLogEntry, PlayerId } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";
import { filterLogByView } from "../../viewmodel/logFormatting.ts";
import { entryText } from "./EventLine.tsx";
import { gameNotesKey } from "./GameNotes.tsx";

/** How much of the log goes with a report. */
export const REPORT_LOG_LINES = 30;
const NOTE_MAX = 2000;
/** How long the "Sent" confirmation stays before the form closes. */
export const REPORT_SENT_MS = 2500;

export interface PlayerReport {
  kind: "player";
  note: string;
  key?: string;
  turn?: number;
  step?: string;
  prompt?: string;
  log: string[];
  table: "new" | "phase";
  client: string;
  mode?: string;
}

/**
 * The last log lines as this player's log panel shows them: the engine's
 * hidden-information and debug entries are left out, so a report carries
 * nothing the player couldn't see.
 */
export function visibleLogLines(log: readonly GameLogEntry[], viewer: PlayerId, count = REPORT_LOG_LINES): string[] {
  return filterLogByView([...log], "details")
    .filter((entry) => entry.segments.length > 0)
    .slice(-count)
    .map((entry) => entryText(entry, viewer))
    .filter(Boolean);
}

/** What a report sends: the game as it stands on this player's screen, and their note. */
export function buildReport(note: string, viewer: PlayerId, matchKey?: string | null): PlayerReport {
  const { gameState, waitingFor, logHistory } = useGameStore.getState();
  const mode = new URLSearchParams(window.location.search).get("mode") ?? undefined;
  return {
    kind: "player",
    note: note.trim().slice(0, NOTE_MAX),
    key: matchKey ?? gameNotesKey() ?? undefined,
    turn: gameState?.turn_number,
    step: gameState?.phase,
    prompt: waitingFor?.type,
    log: visibleLogLines(logHistory ?? [], viewer),
    // The form lives on the team table; Phase's own board has no report control.
    table: "new",
    client: `${__APP_VERSION__} ${__BUILD_HASH__}`,
    mode: mode && /^[a-z-]{1,20}$/.test(mode) ? mode : undefined,
  };
}

/** Reports go to the team workspace, so only a signed-in team player can send one. */
export function canReport(): boolean {
  return teamProfileName() != null;
}

interface ReportFormProps {
  viewer: PlayerId;
  /** The match key when the caller kept it (the game-over screen); otherwise read now. */
  matchKey?: string | null;
  onClose: () => void;
}

/**
 * A note about something that went wrong, sent with the game code, turn,
 * prompt, recent log and client build. The board is read when the player
 * opens the form, so the report shows the moment they noticed.
 */
export function ReportForm({ viewer, matchKey, onClose }: ReportFormProps) {
  const [note, setNote] = useState("");
  const [status, setStatus] = useState<"" | "sending" | "sent" | "failed" | "signin">("");
  const snapshot = useRef<PlayerReport | null>(null);
  if (!snapshot.current) snapshot.current = buildReport("", viewer, matchKey);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => field.current?.focus(), []);
  // Callers pass a new onClose each render, and the table re-renders often:
  // keep the latest in a ref so the close timer isn't restarted by each render.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    if (status !== "sent") return;
    const t = window.setTimeout(() => close.current(), REPORT_SENT_MS);
    return () => window.clearTimeout(t);
  }, [status]);

  const send = async () => {
    setStatus("sending");
    try {
      const res = await fetch("/api/auth/table-reports", {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...snapshot.current, note: note.trim().slice(0, NOTE_MAX) }),
      });
      setStatus(res.ok ? "sent" : res.status === 401 ? "signin" : "failed");
    } catch {
      setStatus("failed");
    }
  };

  // The live region stays mounted while the form gives way to the Sent view,
  // so screen readers announce the confirmation (a region that appears with
  // its text already in it is often not read).
  const announce = (
    <span key="announce" className="sr-only" aria-live="polite">
      {status === "sent" ? "Sent. Thanks for the report." : ""}
    </span>
  );

  if (status === "sent") {
    return [
      <div key="body" className="tt-report tt-report-sent" aria-hidden="true">
        Sent. Thanks for the report.
      </div>,
      announce,
    ];
  }

  return [
    <form
      key="body"
      className="tt-report"
      onSubmit={(e) => {
        e.preventDefault();
        if (note.trim() && status !== "sending") void send();
      }}
    >
      <label>
        <span>What went wrong?</span>
        <textarea
          ref={field}
          rows={3}
          maxLength={NOTE_MAX}
          value={note}
          onChange={(e) => setNote(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) e.currentTarget.form?.requestSubmit();
          }}
        />
      </label>
      <div className="tt-report-foot">
        <span className={`tt-notes-status${status === "failed" || status === "signin" ? " bad" : ""}`} aria-live="polite">
          {status === "sending"
            ? "Sending…"
            : status === "failed"
                ? "Couldn't send. Try again."
                : status === "signin"
                  ? "Sign in to the workshop to send reports."
                  : "Sends the game code, turn and recent log too."}
        </span>
        <button type="button" className="tt-pill" onClick={onClose}>
          Cancel
        </button>
        <button type="submit" className="tt-pill on" disabled={!note.trim() || status === "sending"}>
          Send
        </button>
      </div>
    </form>,
    announce,
  ];
}
