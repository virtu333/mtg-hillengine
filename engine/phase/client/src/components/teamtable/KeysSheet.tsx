import { useEffect, useRef } from "react";

import { cancelPassPress } from "./passPress.ts";
import { useTableStore } from "./tableStore.ts";

/** The table's keys, in three groups: pass, stop, decide. Opened with ?. */
export function KeysSheet({ opponentName, top, takeback }: { opponentName: string; top: number; takeback: string | null }) {
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const close = useRef<HTMLButtonElement>(null);
  // Opening it drops a Space press still going down, and puts focus inside.
  useEffect(() => {
    cancelPassPress();
    close.current?.focus();
  }, []);
  const groups: { title: string; rows: [string, string][] }[] = [
    {
      title: "Pass",
      rows: [
        ["Space", "Pass once"],
        ["Hold Space", `Keep passing until ${opponentName} acts or your next turn. With a stack, resolve all of it.`],
        ["⇧ Hold Space", `Pass to end of turn, even if ${opponentName} acts`],
        ["Esc", "Stop passing"],
      ],
    },
    {
      title: "Stop",
      rows: [
        ["H", "Stop at my next priority"],
        ["F", "Full control this turn"],
        ["S", "Stops"],
      ],
    },
    {
      title: "Decide",
      rows: [
        ["Enter", "Confirm what the big button says"],
        ["⇧ Enter", "Confirm and keep priority"],
        ["Esc", "Back out one step"],
        ...(takeback ? ([["Z", takeback]] as [string, string][]) : []),
        ["T", "Tap lands while paying"],
      ],
    },
  ];
  return (
    <div
      className="tt-sheet tt-keys"
      role="dialog"
      aria-label="Keys"
      style={{ top, left: "50%", transform: "translateX(-50%)" }}
    >
      {groups.map((g) => (
        <div key={g.title} className="tt-keys-group">
          <div className="tt-keys-title">{g.title}</div>
          {g.rows.map(([key, what]) => (
            <div key={key + what} className="tt-keys-row">
              <kbd className="tt-kc">{key}</kbd>
              <span>{what}</span>
            </div>
          ))}
        </div>
      ))}
      <div style={{ display: "flex", justifyContent: "flex-end" }}>
        <button ref={close} type="button" className="tt-pill" style={{ height: 32, fontSize: 12 }} onClick={() => setOpenPanel(null)}>
          Close
        </button>
      </div>
    </div>
  );
}
