import { useState } from "react";

import { useGameStore } from "../../stores/gameStore.ts";
import { NameCard } from "./read/NameCard.tsx";
import { type NoteStatus, type ReadState, useMulliganNote } from "./mulliganNote.ts";
import { MAX_FILED_GAME, useOpeningKey } from "./openingHand.ts";

const STATUS_TEXT: Record<NoteStatus, string> = {
  "": "",
  saving: "Saving…",
  saved: "Saved to the workspace",
  failed: "Couldn't save. Trying again.",
  refused: "Couldn't save this note.",
  signin: "Sign in to the workspace to save.",
};
const statusText = (s: NoteStatus) => STATUS_TEXT[s];
const bad = (s: NoteStatus) => s === "failed" || s === "refused" || s === "signin";
const READ_TEXT: Record<ReadState, string> = {
  loading: "Loading…",
  failed: "Couldn't load your saved note. Trying again.",
  signin: "Sign in to the workspace to see your note.",
  ok: "",
};

/**
 * On the keep-or-mulligan prompt: a quiet way to write down why, while the decision is fresh.
 * The note goes with the hand to the deck's Hands tab in the workspace.
 */
export function MulliganNoteField() {
  const key = useOpeningKey();
  const game = useGameStore((s) => s.gameState?.game_number ?? 1);
  const [open, setOpen] = useState(false);
  if (!key || game > MAX_FILED_GAME) return null;
  if (!open) {
    return (
      <button type="button" className="tt-link" style={{ marginRight: 0 }} onClick={() => setOpen(true)}>
        Add mulligan notes
      </button>
    );
  }
  return <NoteBox matchKey={key} game={game} autoFocus />;
}

function NoteBox({ matchKey, game, autoFocus = false }: { matchKey: string; game: number; autoFocus?: boolean }) {
  const { note, write, status, readOk, readState } = useMulliganNote(matchKey, game);
  return (
    <div className="tt-notes tt-mull-box">
      <label>
        <span>Mulligan notes</span>
        <textarea
          rows={2}
          maxLength={2000}
          value={note}
          autoFocus={autoFocus}
          // Until the saved note is read, typing could replace it unseen.
          readOnly={!readOk}
          placeholder={readOk ? "Why you'd keep or mulligan this" : READ_TEXT[readState]}
          onChange={(e) => write(e.target.value)}
        />
      </label>
      <span className={`tt-notes-status${bad(status) ? " bad" : ""}`} aria-live="polite">{statusText(status)}</span>
    </div>
  );
}

/**
 * After a game: the hand this player kept, with a prompt to add mulligan notes, or leave it for
 * later (the hand is marked on the deck's Hands tab), or dismiss the prompt for this game.
 */
export function MulliganNotes({ matchKey, game }: { matchKey: string; game: number }) {
  const { row, note, write, status, mark, readOk } = useMulliganNote(matchKey, game);
  const [writing, setWriting] = useState(false);
  if (game > MAX_FILED_GAME || !row || row.dismissed || (!row.seen.length && !row.note)) return null;

  const kept = row.seen.at(-1);
  const mulligans = row.mulligans + Math.max(0, row.seen.length - 1);
  const summary = !kept
    ? ""
    : mulligans === 0
      ? "Kept 7"
      : `Kept ${7 - row.bottom.length} after ${mulligans === 1 ? "a mulligan" : `${mulligans} mulligans`}`;
  const bottom = [...row.bottom];
  const showBox = writing || !!note || !!row.note;

  return (
    <div className="tt-mull" role="group" aria-label="Opening hand">
      <div className="tt-mull-head">
        <span>Your opening hand{summary && ` · ${summary}`}</span>
      </div>
      {kept && (
        <div className="tt-mull-cards">
          {kept.map((name, i) => {
            const j = bottom.indexOf(name);
            const down = j >= 0;
            if (down) bottom.splice(j, 1);
            return (
              <div key={i} className={`tt-mull-card${down ? " down" : ""}`} title={down ? `${name} (bottom)` : name}>
                <NameCard name={name} />
              </div>
            );
          })}
        </div>
      )}
      {showBox ? (
        <div className="tt-mull-note">
          <label htmlFor={`tt-mull-note-${game}`}>Mulligan notes</label>
          <textarea
            rows={2}
            maxLength={2000}
            value={note}
            autoFocus={writing}
            id={`tt-mull-note-${game}`}
            // A save's answer can show the row before the read lands: until then, no typing.
            readOnly={!readOk}
            placeholder="Why you kept or mulliganed, what you'd do next time"
            onChange={(e) => write(e.target.value)}
          />
          <span className={`tt-notes-status${bad(status) ? " bad" : ""}`} aria-live="polite">{statusText(status)}</span>
        </div>
      ) : row.later ? (
        <div className="tt-mull-actions">
          <span className="tt-notes-status">On the deck's Hands tab for later</span>
          <button type="button" className="tt-link" onClick={() => setWriting(true)}>
            Add notes now
          </button>
        </div>
      ) : (
        <div className="tt-mull-actions">
          <button type="button" className="tt-btn tt-quiet tt-mull-btn" onClick={() => setWriting(true)}>
            Add mulligan notes
          </button>
          <button type="button" className="tt-btn tt-quiet tt-mull-btn" onClick={() => mark({ later: true })}>
            Later
          </button>
          <button type="button" className="tt-link" onClick={() => mark({ dismissed: true })}>
            Dismiss
          </button>
          {bad(status) && <span className="tt-notes-status bad">{statusText(status)}</span>}
        </div>
      )}
    </div>
  );
}
