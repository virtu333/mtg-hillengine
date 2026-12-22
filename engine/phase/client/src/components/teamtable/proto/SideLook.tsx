import type { ReactNode } from "react";
import { CardImage } from "../../card/CardImage.tsx";
import { RichLabel } from "../../mana/RichLabel.tsx";

export interface SideCol { title: string; rows: string[]; count: number }
interface Props {
  columns: SideCol[];
  main: ReadonlyMap<string, number>;
  baseMain: ReadonlyMap<string, number>;
  side: ReadonlyMap<string, number>;
  baseSide: ReadonlyMap<string, number>;
  sideNames: string[];
  sideN: number;
  cost: (n: string) => string | null;
  locked: boolean;
  move: (n: string, toMain: boolean) => void;
  showPeek: (n: string, el: HTMLElement) => void;
  hidePeek: () => void;
  notes: ReactNode;
}
/** Sideboarding on the table: the deck in piles by cost, the sideboard as a list beside it. */
export function SideLook({ columns, main, baseMain, side, baseSide, sideNames, sideN, cost, locked, move, showPeek, hidePeek, notes }: Props) {
  const order = [...columns.filter((c) => c.title !== "Lands"), ...columns.filter((c) => c.title === "Lands")];
  return (
    <div className="sbl">
      <div className="sbl-piles">
        {order.map((col) => {
          const live = col.rows.filter((n) => (main.get(n) ?? 0) > 0);
          const gone = col.rows.filter((n) => (main.get(n) ?? 0) === 0);
          return (
            <div key={col.title} className="sbl-col">
              <div className="sbl-h">
                {/^\d/.test(col.title) ? <RichLabel text={`{${col.title[0]}}${col.title.slice(1)}`} size="sm" /> : <span>{col.title}</span>}
                <b>{col.count}</b>
              </div>
              <div className="sbl-pile">
                {live.map((n) => {
                  const now = main.get(n) ?? 0;
                  const d = now - (baseMain.get(n) ?? 0);
                  return (
                    <button key={n} type="button" className={`sbl-card${d > 0 ? " up" : d < 0 ? " dn" : ""}`}
                      aria-label={`Move one ${n} to the sideboard`} disabled={locked} onClick={() => move(n, false)}
                      onMouseEnter={(e) => showPeek(n, e.currentTarget)} onMouseLeave={hidePeek}>
                      <CardImage cardName={n} size="normal" />
                      <span className="sbl-x">×{now}{d !== 0 && <i>{d > 0 ? `+${d}` : `−${-d}`}</i>}</span>
                    </button>
                  );
                })}
              </div>
              {gone.map((n) => (
                <button key={n} type="button" className="sbl-gone" disabled={locked} onClick={() => move(n, true)}><s>{n}</s><b>−{baseMain.get(n)}</b></button>
              ))}
            </div>
          );
        })}
      </div>
      <div className="sbl-right">
        <div className="sbl-h"><span>Sideboard</span><b>{sideN}</b></div>
        <div className="sbl-list">
          {sideNames.map((n) => {
            const k = side.get(n) ?? 0;
            const d = k - (baseSide.get(n) ?? 0);
            const c = cost(n);
            return (
              <button key={n} type="button" className={`sbl-row${k === 0 ? " zero" : ""}`} disabled={locked || k === 0} aria-label={`Bring in one ${n}`}
                onClick={() => move(n, true)} onMouseEnter={(e) => showPeek(n, e.currentTarget)} onMouseLeave={hidePeek}>
                <span className="tt-thumb"><span className="tt-face"><CardImage cardName={n} size="normal" /></span></span>
                <b>{k}</b>
                <span className="sbl-name">{n}</span>
                {d !== 0 && <i className={d < 0 ? "in" : "out"}>{d < 0 ? `${-d} in` : `${d} out`}</i>}
                {c && <RichLabel text={c} size="xs" />}
              </button>
            );
          })}
        </div>
        {notes}
      </div>
    </div>
  );
}
