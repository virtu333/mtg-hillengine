import { useEffect, useState } from "react";

import { useGameStore } from "../../stores/gameStore.ts";
import { NameCard } from "./read/NameCard.tsx";
import { type NoteStatus, openNote, type ReadState, useMulliganNote, useNoteOpened } from "./mulliganNote.ts";
import { MAX_FILED_GAME, useOpeningKey } from "./openingHand.ts";

const STATUS_TEXT: Record<NoteStatus, string> = {
  "": "",
  saving: "Saving…",
  saved: "Saved to the workshop",
  merged: "Changed somewhere else too. Both texts kept and saved.",
  toolong: "Changed somewhere else too. Both texts together are over 2,000 characters: shorten the note to save it.",
  failed: "Couldn't save. Trying again.",
  refused: "Couldn't save this note.",
  signin: "Sign in to the workshop to save.",
};
const statusText = (s: NoteStatus) => STATUS_TEXT[s];
const bad = (s: NoteStatus) => s === "failed" || s === "refused" || s === "signin" || s === "toolong";
const READ_TEXT: Record<ReadState, string> = {
  loading: "Loading…",
  failed: "Couldn't load your saved note. Trying again.",
  signin: "Sign in to the workshop to see your note.",
  ok: "",
};

/**
 * On every mulligan screen (keep or mulligan, the cards to put on the bottom, the wait for the
 * opponent): a quiet way to write down why, while the decision is fresh. One note per game,
 * the same box on each screen; it goes with the hand to the deck's Hands tab in the workspace.
 */
export function MulliganNoteField({ onTyping }: { onTyping?: (typing: boolean) => void }) {
  const key = useOpeningKey();
  const game = useGameStore((s) => s.gameState?.game_number ?? 1);
  const id = `${key}#${game}`;
  const opened = useNoteOpened(id);
  // Focus goes to the box when the player opens it here, not when it reopens on the next screen.
  const [clicked, setClicked] = useState<string | null>(null);
  if (!key || game > MAX_FILED_GAME) return null;
  if (!opened) {
    return (
      <button
        type="button"
        className="tt-link"
        style={{ marginRight: 0 }}
        onClick={() => {
          openNote(id);
          setClicked(id);
        }}
      >
        Add mulligan notes
      </button>
    );
  }
  return <NoteBox key={id} matchKey={key} game={game} autoFocus={clicked === id} onTyping={onTyping} />;
}


function NoteBox({ matchKey, game, autoFocus = false, onTyping }: {
  matchKey: string;
  game: number;
  autoFocus?: boolean;
  onTyping?: (typing: boolean) => void;
}) {
  const { note, write, status, readOk, readState } = useMulliganNote(matchKey, game);
  // A box that goes away can't be typing in any more.
  useEffect(() => () => onTyping?.(false), [onTyping]);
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
          onFocus={() => onTyping?.(true)}
          onBlur={() => onTyping?.(false)}
          onKeyDown={(e) => {
            if (e.key === "Escape") e.currentTarget.blur();
          }}
        />
      </label>
      <span className={`tt-notes-status${bad(status) ? " bad" : ""}`} aria-live="polite">{statusText(status)}</span>
    </div>
  );
}

/**
 * After a game: each seven this player threw back, the hand they kept, and a prompt to add mulligan notes, or leave it for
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
  const thrownBack = row.seen.slice(0, -1);

  return (
    <div className="tt-mull" role="group" aria-label="Opening hand">
      <div className="tt-mull-head">
        <span>Your opening hand{summary && ` · ${summary}`}</span>
      </div>
      {thrownBack.map((seven, n) => (
        <div key={`m${n}`} className="tt-mull-seven" aria-label={`Mulligan ${row.mulligans + n + 1}`}>
          <span className="tt-mull-step">Mulliganed</span>
          <div className="tt-mull-cards">
            {seven.map((name, i) => (
              <div key={i} className="tt-mull-card" title={name}>
                <NameCard name={name} />
              </div>
            ))}
          </div>
        </div>
      ))}
      {kept && thrownBack.length > 0 && <span className="tt-mull-step">Kept</span>}
      {kept && (
        <div className="tt-mull-cards" aria-label="Kept hand">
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
