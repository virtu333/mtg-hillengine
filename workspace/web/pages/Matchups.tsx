import { useState } from 'react';
import { MIN_MATCHES, type CellStats, type Matrix } from '../../shared/analytics.ts';
import { played } from '../../shared/stats.ts';
import { pct, rec, useApi } from '../ui.tsx';
import { SimGrid } from './SimMatchups.tsx';

const SOURCES: [string, string][] = [['controlled', 'Controlled tests'], ['rehearsal', 'Rehearsals'], ['controlled,rehearsal', 'Both'], ['sim', 'Simulated']];

export function MatchupsPage() {
  const [modes, setModes] = useState('controlled');
  const [allVersions, setAllVersions] = useState(false);
  const sim = modes === 'sim';
  const { data } = useApi<Matrix>(sim ? null : `/analytics/matrix?modes=${modes}&current=${allVersions ? 0 : 1}`, [modes, allVersions]);
  const [sel, setSel] = useState<{ row: string; col: string } | null>(null);
  const cell = sel && data?.rows.find((r) => r.deck.id === sel.row)?.cells[sel.col];

  return (
    <>
      <div className="bar">
        <h1>Matchups</h1>
        <div className="grow" />
        {!sim && <label className="small bar" style={{ gap: 6 }}><input type="checkbox" checked={allVersions} onChange={(e) => setAllVersions(e.target.checked)} />All versions</label>}
        <select className="select" aria-label="Results from" value={modes} onChange={(e) => setModes(e.target.value)}>{SOURCES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select>
      </div>
      {sim && <SimGrid />}
      {!sim && data && (!data.rows.length || !data.columns.length) ? (
        <div className="card empty">No counted matches yet.</div>
      ) : !sim && data && (
        <div className="card scroll" style={{ padding: '8px 16px' }}>
          <table className="t" style={{ minWidth: 160 * (data.columns.length + 2) }}>
            <thead><tr><th style={{ width: 200 }} />{data.columns.map((c) => <th key={c.id}>{c.name}</th>)}<th>Field</th></tr></thead>
            <tbody>
              {data.rows.map((r) => (
                <tr key={r.deck.id}>
                  <th scope="row" style={{ fontWeight: 600 }}>{r.deck.name}</th>
                  {data.columns.map((c) => <Cell key={c.id} c={r.cells[c.id]} on={sel?.row === r.deck.id && sel.col === c.id} pick={() => setSel({ row: r.deck.id, col: c.id })} />)}
                  <td>{r.field ? <strong>{pct(r.field.winRate)}</strong> : <span className="muted">—</span>}{r.field && r.field.coverage < 0.999 && <div className="small muted">{pct(r.field.coverage)} of field</div>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {!sim && cell && sel && data && <Detail c={cell} title={`${data.rows.find((r) => r.deck.id === sel.row)!.deck.name} vs ${data.columns.find((c) => c.id === sel.col)!.name}`} />}
    </>
  );
}

function Cell({ c, on, pick }: { c?: CellStats; on: boolean; pick: () => void }) {
  if (!c) return <td />;
  const n = played(c.matches);
  const enough = n >= MIN_MATCHES;
  const bg = !enough ? undefined : c.interval.lo > 0.5 ? '#E3F1E7' : c.interval.hi < 0.5 ? '#FBEBDD' : c.interval.p >= 0.5 ? 'var(--tint-good)' : 'var(--tint-bad)';
  return (
    <td style={{ background: bg, cursor: 'pointer', outline: on ? '2px solid var(--accent)' : undefined, outlineOffset: -2 }} onClick={pick}>
      {enough ? <><strong style={{ fontSize: 15 }}>{pct(c.interval.p)}</strong> <span className="small muted">{rec(c.matches)}</span><div className="small muted">{Math.round(c.interval.lo * 100)}–{Math.round(c.interval.hi * 100)}</div></> : <span className="small muted">{rec(c.matches)}</span>}
    </td>
  );
}

function Detail({ c, title }: { c: CellStats; title: string }) {
  const losses = Object.entries(c.lossReasons).sort((a, b) => b[1] - a[1]);
  const max = Math.max(1, ...losses.map(([, n]) => n));
  return (
    <section className="card col" style={{ gap: 16, maxWidth: 900 }}>
      <h2>{title}</h2>
      <div className="bar" style={{ gap: 32 }}>
        {([['Matches', c.matches], ['Game 1', c.game1], ['Post-board', c.postBoard], ['Play', c.onPlay], ['Draw', c.onDraw]] as const).map(([l, r]) => (
          <div key={l}><div className="small muted">{l}</div><div className="stat">{rec(r)}</div></div>
        ))}
      </div>
      {!!losses.length && (
        <div className="col bars" style={{ gap: 6 }}>
          <div className="small muted">Losses</div>
          {losses.map(([why, n]) => <div key={why}><span>{why}</span><i style={{ width: (n / max) * 160, background: why === 'Untagged' ? '#C9C6BD' : undefined }} /><span>{n}</span></div>)}
        </div>
      )}
    </section>
  );
}
