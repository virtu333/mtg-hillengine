import { useState } from 'react';
import type { OutsideCell, OutsideMatrix, PickRow, Range3 } from '../../shared/outside.ts';
import { fmtDate, pct, Term, useApi } from '../ui.tsx';
import { COVERAGE_TIP, FIELD_WIN_TIP } from '../terms.ts';

/** Outside matchup data (MTGDecks and the like). Its own grid, never merged with our matches or the simulator's. */
export function OutsideGrid({ format = 'standard' }: { format?: string }) {
  const [id, setId] = useState('');
  const { data, error } = useApi<OutsideMatrix>(`/analytics/outside?format=${format}${id ? `&id=${encodeURIComponent(id)}` : ''}`, [id]);
  const [sel, setSel] = useState<{ row: string; col: string } | null>(null);
  if (error) return <div className="card empty">{error}</div>;
  if (!data) return null;
  if (!data.study) return <div className="card empty">No outside data yet.</div>;
  if (!data.rows.length) return <div className="card empty">None of the decks in {data.study.source}'s data match a current deck name.</div>;
  const s = data.study;
  const name = (x: string) => data.columns.find((c) => c.id === x)?.name ?? '';
  const cell = sel && data.rows.find((r) => r.deck.id === sel.row)?.cells[sel.col];
  return (
    <>
      <div className="bar">
        <span className="small muted">{s.url ? <a href={s.url} target="_blank" rel="noreferrer">{s.source}</a> : s.source}, {s.window}. {s.label}.</span>
        <div className="grow" />
        {data.studies.length > 1 && (
          <select className="select" aria-label="Outside data" value={s.id} onChange={(e) => { setId(e.target.value); setSel(null); }}>
            {data.studies.map((x) => <option key={x.id} value={x.id}>{x.source}, {fmtDate(x.fetchedAt)}</option>)}
          </select>
        )}
      </div>
      <div className="card scroll" style={{ padding: '8px 16px' }}>
        <table className="t" style={{ minWidth: 120 * (data.columns.length + 3) }}>
          <thead><tr><th style={{ width: 200 }} />{data.columns.map((c) => <th key={c.id}>{c.name}</th>)}<th><Term tip={FIELD_WIN_TIP}>Field</Term></th><th><Term tip="Win rate against every opponent in this data, not only the decks shown.">All</Term></th></tr></thead>
          <tbody>
            {data.rows.map((r) => (
              <tr key={r.deck.id}>
                <th scope="row" style={{ fontWeight: 600 }}>{r.deck.name}</th>
                {data.columns.map((c) => <Cell key={c.id} c={r.cells[c.id]} on={sel?.row === r.deck.id && sel.col === c.id} pick={() => setSel({ row: r.deck.id, col: c.id })} />)}
                <td>{r.field ? <strong>{pct(r.field.winRate)}</strong> : <span className="muted">—</span>}{r.field && r.field.coverage < 0.999 && <div className="small muted"><Term tip={COVERAGE_TIP}>{pct(r.field.coverage)} of field</Term></div>}</td>
                <Cell c={r.overall} on={false} pick={() => {}} />
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {cell && sel && (
        <section className="card col" style={{ gap: 8, maxWidth: 900 }}>
          <h2>{name(sel.row)} vs {name(sel.col)}</h2>
          <div>{pct(cell.winRate.p)} over {cell.n} matches, 95% interval {pct(cell.winRate.lo)}–{pct(cell.winRate.hi)}.</div>
          <div className="small muted">Read as {s.archetypes[name(sel.row)] ?? name(sel.row)} vs {s.archetypes[name(sel.col)] ?? name(sel.col)}. Average pilots with average lists.</div>
        </section>
      )}
      {s.pick && <Pick pick={s.pick} />}
      {s.note && <div className="small muted" style={{ maxWidth: 900, whiteSpace: 'pre-wrap' }}>{s.note}</div>}
    </>
  );
}

function Cell({ c, on, pick }: { c?: OutsideCell; on: boolean; pick: () => void }) {
  if (!c) return <td />;
  const i = c.winRate;
  const bg = i.lo > 0.5 ? 'var(--win)' : i.hi < 0.5 ? 'var(--loss)' : undefined;
  return (
    <td style={{ background: bg, cursor: 'pointer', outline: on ? '2px solid var(--accent)' : undefined, outlineOffset: -2 }} onClick={pick}>
      <strong style={{ fontSize: 15, opacity: c.n < 20 ? 0.5 : 1 }}>{pct(i.p)}</strong>
      <div className="small muted">{c.n}</div>
    </td>
  );
}

const range = (r: Range3, digits = 0) => {
  const f = (x: number) => (x * 100).toFixed(digits);
  return <>{f(r[1])}% <span className="small muted">{f(r[0])}–{f(r[2])}</span></>;
};

function Pick({ pick }: { pick: NonNullable<NonNullable<OutsideMatrix['study']>['pick']> }) {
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
      <table className="t">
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
      </table>
      {pick.note && <div className="small muted" style={{ whiteSpace: 'pre-wrap' }}>{pick.note}</div>}
    </section>
  );
}
