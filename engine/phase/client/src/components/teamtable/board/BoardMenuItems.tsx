import { useState } from "react";

import { BOARDS, boardById } from "./boards.ts";
import { useBoardPrefs } from "./boardPrefs.ts";

/** Rows for the table's ⋯ menu: the board (opens a short list) and the board's room sound. */
export function BoardMenuItems() {
  const board = useBoardPrefs((s) => boardById(s.board).id);
  const setBoard = useBoardPrefs((s) => s.setBoard);
  const sound = useBoardPrefs((s) => s.sound);
  const setSound = useBoardPrefs((s) => s.setSound);
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" role="menuitem" className="tt-mi" aria-haspopup="true" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span>Board</span>
        <span className="tt-mk">{boardById(board).name}</span>
      </button>
      {open && (
        <div className="tt-b-list" role="group" aria-label="Board">
          {BOARDS.map((b) => (
            <button
              key={b.id}
              type="button"
              role="menuitemradio"
              aria-checked={board === b.id}
              className={`tt-mi tt-b-opt${board === b.id ? " on" : ""}`}
              onClick={() => setBoard(b.id)}
            >
              <span className="tt-b-sw" style={{ background: b.swatch }} />
              <span style={{ flex: 1 }}>{b.name}</span>
            </button>
          ))}
        </div>
      )}
      {board !== "felt" && (
        <button type="button" role="menuitemcheckbox" aria-checked={sound} className="tt-mi" onClick={() => setSound(!sound)}>
          <span>Board sound</span>
          <span className="tt-mk">{sound ? "On" : "Off"}</span>
        </button>
      )}
    </>
  );
}
