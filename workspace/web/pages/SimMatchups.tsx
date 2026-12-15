import { useState } from 'react';
import type { SimCell, SimMatrix } from '../../shared/sim.ts';
import { Hint, pct, rec, useApi, fmtDate } from '../ui.tsx';

/** Simulated matchups. Separate from the human grid: never merged with played matches. */
export function SimGrid({ format = 'standard' }: { format?: string }) {
  const [pilot, setPilot] = useState('');
  const { data } = useApi<SimMatrix>(`/analytics/sim-matrix?format=${format}${pilot ? `&pilot=${encodeURIComponent(pilot)}` : ''}`);
  const [sel, setSel] = useState<{ row: string; col: string } | null>(null);
  if (!data) return null;
  if (!data.rows.length) return <div className="card empty">No simulated results yet.</div>;
  const cell = sel && data.rows.find((r) => r.deck.id === sel.row)?.cells[sel.col];
  const name = (id: string) => data.columns.find((c) => c.id === id)?.name ?? '';
  return (
    <>
      {data.pilots.length > 1 && (
        <div className="bar"><Hint tip="Which computer player piloted the decks."><select className="select" aria-label="Pilots" value={data.pilot} onChange={(e) => { setPilot(e.target.value); setSel(null); }}>{data.pilots.map((p) => <option key={p} value={p}>{p}</option>)}</select></Hint></div>
      )}
      <div className="card scroll" style={{ padding: '8px 16px' }}>
        <table className="t" style={{ minWidth: 160 * (data.columns.length + 1) }}>
          <thead><tr><th style={{ width: 200 }} />{data.columns.map((c) => <th key={c.id}>{c.name}</th>)}</tr></thead>
          <tbody>
            {data.rows.map((r) => (
              <tr key={r.deck.id}>
                <th scope="row" style={{ fontWeight: 600 }}>{r.deck.name}</th>
                {data.columns.map((c) => <Cell key={c.id} c={r.cells[c.id]} on={sel?.row === r.deck.id && sel.col === c.id} pick={() => setSel({ row: r.deck.id, col: c.id })} />)}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {cell && sel && <Detail c={cell} title={`${name(sel.row)} vs ${name(sel.col)}`} />}
    </>
  );
}

function Cell({ c, on, pick }: { c?: SimCell; on: boolean; pick: () => void }) {
  if (!c) return <td />;
  const i = c.winRate;
  const bg = i.lo > 0.5 ? '#E3F1E7' : i.hi < 0.5 ? '#FBEBDD' : undefined;
  const warn = !!(c.boardNotes?.me || c.boardNotes?.opp) || c.controls.me === false || c.controls.opp === false || c.study.unresolved.engineErrors + c.study.unresolved.unfinished > 0 || c.study.replayCheck.startsWith('FAILED');
  return (
    <td style={{ background: bg, cursor: 'pointer', outline: on ? '2px solid var(--accent)' : undefined, outlineOffset: -2 }} onClick={pick}>
      <strong style={{ fontSize: 15 }}>{pct(i.p)}</strong>{warn && <span className="small" style={{ color: 'var(--bad)' }}> !</span>}
      <div className="small muted">{Math.round(i.lo * 100)}–{Math.round(i.hi * 100)}</div>
    </td>
  );
}

function Detail({ c, title }: { c: SimCell; title: string }) {
  const s = c.study;
  const unresolved = s.unresolved.unfinished + s.unresolved.engineErrors;
  const control = (x?: boolean) => (x === undefined ? 'not run' : x ? 'passed' : 'failed');
  return (
    <section className="card col" style={{ gap: 16, maxWidth: 900 }}>
      <h2>{title}</h2>
      <div className="small muted">{s.label === 'exploratory simulation' ? 'Exploratory simulation' : s.label}, {s.unit === 'game1' ? 'game 1 only' : 'best of three'}. {c.pilot} vs {c.oppPilot}. {fmtDate(s.receivedAt)}.</div>
      <div className="bar" style={{ gap: 32 }}>
        {([...(c.matches ? [['Matches', c.matches], ['Game 1', c.game1], ['Games 2–3', c.postBoard]] : [['Games', c.games]]), ['Play', c.onPlay], ['Draw', c.onDraw]] as [string, SimCell['games'] | undefined][]).map(([l, r]) => r && (
          <div key={l}><div className="small muted">{l}</div><div className="stat">{rec(r)}</div></div>
        ))}
        {c.matchPoints !== undefined && <div><div className="small muted">Match points</div><div className="stat">{c.matchPoints.toFixed(2)}</div></div>}
      </div>
      <div className="small">
        {s.unit === 'bo3' && (s.board && s.board.mode !== 'none'
          ? <>
            <div>Sideboarding: this deck {plain(c.board.me, c.boardNotes?.me) ?? 'unknown'}; opponent {plain(c.board.opp, c.boardNotes?.opp) ?? 'unknown'}.</div>
            {(c.boardNotes?.me || c.boardNotes?.opp) && <div style={{ color: 'var(--bad)' }}>Not the guide as written. {c.boardNotes.me && `This deck: ${c.boardNotes.me}.`} {c.boardNotes.opp && `Opponent: ${c.boardNotes.opp}.`}</div>}
          </>
          : <div>Nobody sideboarded: games 2 and 3 are main-deck games.</div>)}
        <div>Controls: this deck {control(c.controls.me)}, opponent {control(c.controls.opp)}.</div>
        {s.replayCheck.startsWith('FAILED') && <div style={{ color: 'var(--bad)' }}>Replay check {s.replayCheck}.</div>}
        {s.replayCheck.startsWith('skipped') && <div className="muted">Replay check skipped; the digest still lets a rerun check.</div>}
        {unresolved > 0 && <div>{unresolved} {s.unit === 'bo3' ? 'matches' : 'games'} ended without a result; the win rate could be {pct(c.flipped ? 1 - s.unresolvedRange[1] : s.unresolvedRange[0])}–{pct(c.flipped ? 1 - s.unresolvedRange[0] : s.unresolvedRange[1])}.</div>}
        {c.unverified + c.oppUnverified > 0 && <div>Unverified cards: {c.unverified} in this deck, {c.oppUnverified} in the opponent's.</div>}
        <div className="muted">{s.engine.name} {s.engine.version.slice(0, 9)} · {s.pairs * 2} {s.unit === 'bo3' ? 'matches' : 'games'} from seed {s.baseSeed} · {s.meanTurns.toFixed(1)} turns a game · {s.digest.slice(0, 12)}</div>
      </div>
    </section>
  );
}

/** A plan's summary without the note hillsim appends to it, when the note is shown on its own. */
const plain = (summary?: string, note?: string) => (summary && note && summary.endsWith(` (note: ${note})`) ? summary.slice(0, -` (note: ${note})`.length) : summary);
