import { BOARDS, boardById } from "./boards.ts";
import { useBoardPrefs } from "./boardPrefs.ts";

/** The board picker for table Settings: one tile per board, the chosen one ringed. */
export function BoardRow() {
  const board = useBoardPrefs((s) => boardById(s.board).id);
  const setBoard = useBoardPrefs((s) => s.setBoard);
  return (
    <div className="tt-set-boards" role="radiogroup" aria-label="Board">
      {BOARDS.map((b) => (
        <button
          key={b.id}
          type="button"
          role="radio"
          aria-checked={board === b.id}
          className={`tt-set-board${board === b.id ? " on" : ""}`}
          onClick={() => setBoard(b.id)}
        >
          <span className="tt-set-board-sw" style={{ background: b.swatch }} aria-hidden="true" />
          <span>{b.name}</span>
        </button>
      ))}
    </div>
  );
}

/** The board's room sound. Felt has none, so the row is not shown there. */
export function BoardSoundRow() {
  const board = useBoardPrefs((s) => boardById(s.board).id);
  const sound = useBoardPrefs((s) => s.sound);
  const setSound = useBoardPrefs((s) => s.setSound);
  if (board === "felt") return null;
  return (
    <div className="tt-set-row">
      <span>Board sound</span>
      <span className="tt-m-seg" role="group" aria-label="Board sound">
        {([true, false] as const).map((on) => (
          <button
            key={String(on)}
            type="button"
            className={`tt-m-opt${sound === on ? " on" : ""}`}
            aria-pressed={sound === on}
            onClick={() => setSound(on)}
          >
            {on ? "On" : "Off"}
          </button>
        ))}
      </span>
    </div>
  );
}
