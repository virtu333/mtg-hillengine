import { useEffect, useRef, useState } from "react";

import { loadWsSession } from "../../services/multiplayerSession.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";

/** The workspace's loss reasons (workspace/shared/model.ts LOSS_REASONS); the workspace checks them. */
const LOSS_REASONS = ["Matchup", "Correct lines", "Sideboarding", "Op deck familiarity", "Mana utilization", "Mulligans and draws"];
const SAVE_DELAY_MS = 800;

/**
 * The workspace's key for this match: game code and server generation, the
 * engine's record id without its seed. Only a server game behind the team
 * workspace's sign-in has one; elsewhere there's nowhere to save notes.
 */
export function gameNotesKey(): string | null {
  if (!teamProfileName()) return null;
  const session = loadWsSession();
  return session ? `${session.fullKey.game_code}-${session.fullKey.generation}` : null;
}

interface GameNotesProps {
  matchKey: string;
  game: number;
  lost: boolean;
}

/**
 * Notes on one game, and why you lost it, saved to the workspace as you type.
 * The workspace files them on the match's game once the match is reported.
 */
export function GameNotes({ matchKey, game, lost }: GameNotesProps) {
  const [note, setNote] = useState("");
  const [reason, setReason] = useState("");
  const [status, setStatus] = useState<"" | "saving" | "saved" | "failed">("");
  // Typing before the saved note arrives wins over it.
  const touched = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  // Pick up what this player already wrote for this game (the screen can reopen).
  useEffect(() => {
    let live = true;
    fetch(`/api/auth/game-notes?key=${encodeURIComponent(matchKey)}`, { credentials: "same-origin", headers: { accept: "application/json" } })
      .then((r) => (r.ok ? r.json() : []))
      .then((rows: { game: number; note: string; lossReason?: string }[]) => {
        if (!live || touched.current || !Array.isArray(rows)) return;
        const mine = rows.find((r) => r.game === game);
        if (mine) {
          setNote(mine.note);
          setReason(mine.lossReason ?? "");
        }
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [matchKey, game]);

  const save = (nextNote: string, nextReason: string) => {
    touched.current = true;
    clearTimeout(timer.current);
    setStatus("saving");
    timer.current = setTimeout(() => {
      fetch("/api/auth/game-notes", {
        method: "PUT",
        credentials: "same-origin",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ key: matchKey, game, note: nextNote, lossReason: lost ? nextReason : "" }),
      })
        .then((r) => setStatus(r.ok ? "saved" : "failed"))
        .catch(() => setStatus("failed"));
    }, SAVE_DELAY_MS);
  };
  useEffect(() => () => clearTimeout(timer.current), []);

  return (
    <div className="tt-notes">
      <label>
        <span>Notes on game {game}</span>
        <textarea
          rows={4}
          maxLength={2000}
          value={note}
          placeholder="Keeps, key turns, what you'd board differently"
          onChange={(e) => {
            setNote(e.target.value);
            save(e.target.value, reason);
          }}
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
                onClick={() => {
                  const next = r === reason ? "" : r;
                  setReason(next);
                  save(note, next);
                }}
              >
                {r}
              </button>
            ))}
          </div>
        </div>
      )}
      <span className={`tt-notes-status${status === "failed" ? " bad" : ""}`} aria-live="polite">
        {status === "saved" ? "Saved to the workspace" : status === "failed" ? "Couldn't save. Keep this screen open and try again." : ""}
      </span>
    </div>
  );
}
