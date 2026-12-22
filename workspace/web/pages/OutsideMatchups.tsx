import { useState } from 'react';
import type { OutsideMatrix, PickRow, Range3 } from '../../shared/outside.ts';
import { pct, Term } from '../ui.tsx';

const range = (r: Range3, digits = 0) => {
  const f = (x: number) => (x * 100).toFixed(digits);
  return <>{f(r[1])}% <span className="small muted">{f(r[0])}–{f(r[2])}</span></>;
};

/** Which deck to bring, worked out from outside results (sim/analysis/pick.py). */
export function Pick({ pick }: { pick: NonNullable<NonNullable<OutsideMatrix['study']>['pick']> }) {
  const [k, setK] = useState(0);
  const sc = pick.scenarios[Math.min(k, pick.scenarios.length - 1)];
  const rows: PickRow[] = [...sc.rows].sort((a, b) => b.r11[1] - a.r11[1]);
  return (
    <section className="card col" style={{ gap: 12, maxWidth: 900 }}>
      <div className="bar">
        <h2>{pick.title}</h2>
        <div className="grow" />
        {pick.scenarios.length > 1 && <select className="select" aria-label="Scenario" value={k} onChange={(e) => setK(Number(e.target.value))}>{pick.scenarios.map((x, i) => <option key={x.name} value={i}>{x.name}</option>)}</select>}
      </div>
      <div className="scroll"><table className="t" style={{ minWidth: 620 }}>
        <thead><tr><th />
          <th><Term tip="Match win rate against the field we expect on day one.">Vs day 1</Term></th>
          <th><Term tip="Match win rate against the field we expect on day two.">Vs day 2</Term></th>
          <th><Term tip="Chance of 6 or more wins in the 9 day-one rounds.">Makes day 2</Term></th>
          <th><Term tip="Chance of 11 or more wins in 15 rounds.">11 wins+</Term></th>
          <th><Term tip="Share of sampled fields in which this deck had the best chance of 11 wins.">Best</Term></th>
        </tr></thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.deck}>
              <th scope="row" style={{ fontWeight: 600 }}>{r.deck}</th>
              <td>{range(r.room, 1)}</td><td>{range(r.bracket, 1)}</td><td>{range(r.day2)}</td><td>{range(r.r11, 1)}</td><td>{pct(r.bestShare)}</td>
            </tr>
          ))}
        </tbody>
      </table></div>
      {pick.note && <div className="small muted" style={{ whiteSpace: 'pre-wrap' }}>{pick.note}</div>}
    </section>
  );
}
