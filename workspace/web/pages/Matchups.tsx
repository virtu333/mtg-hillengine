import { useState } from 'react';
import { MIN_MATCHES, type CellStats, type Matrix } from '../../shared/analytics.ts';
import { played } from '../../shared/stats.ts';
import { fmtDate, Hint, pct, rec, Term, useApi } from '../ui.tsx';
import { Playback } from '../voice.tsx';
import { lossReasonLabel, MODE_INFO, type Match, type SessionMode, type VoiceNote } from '../../shared/model.ts';
import { SimGrid } from './SimMatchups.tsx';
import { OutsideGrid } from './OutsideMatchups.tsx';
import type { DeckSummary } from '../types.ts';
import { FORMATS } from '../../shared/legality.ts';
import { COVERAGE_TIP, FIELD_WIN_TIP } from '../terms.ts';

const SOURCES: [string, string, string][] = [
  ['counted', 'Team games', MODE_INFO.counted.tip],
  ['controlled', 'Question tests', MODE_INFO.controlled.tip],
  ['ladder', 'MTGO / Arena', MODE_INFO.ladder.tip],
  ['tournament', 'Tournaments', MODE_INFO.tournament.tip],
  ['rehearsal', 'Mock tournaments', MODE_INFO.rehearsal.tip],
  ['counted,controlled,ladder,tournament,rehearsal', 'All counted', 'Team games, question tests, MTGO / Arena, tournaments and mock tournaments. Games not counted are left out.'],
  ['sim', 'Simulated', 'Computer against computer, from our simulator.'],
  ['outside', 'Outside data', 'Published win rates from outside the team.'],
];


export function MatchupsPage() {
  const [modes, setModes] = useState('counted,controlled,ladder,tournament,rehearsal');
  const [allVersions, setAllVersions] = useState(false);
  // Which table help the games were played with. '' means any, including games logged by hand.
  const [assist, setAssist] = useState('');
  const [format, setFormat] = useState('standard');
  // Each format has its own grid. The picker shows only once decks exist in more than one format.
  const decks = useApi<DeckSummary[]>('/decks');
  const formats = [...new Set(['standard', ...(decks.data ?? []).filter((d) => !d.archived).map((d) => d.format)])];
  const sim = modes === 'sim' || modes === 'outside';
  const { data } = useApi<Matrix>(sim ? null : `/analytics/matrix?modes=${modes}&current=${allVersions ? 0 : 1}&format=${format}${assist ? `&assist=${assist}` : ''}`, [modes, allVersions, format, assist]);
  const [sel, setSel] = useState<{ row: string; col: string } | null>(null);
  const cell = sel && data?.rows.find((r) => r.deck.id === sel.row)?.cells[sel.col];

  return (
    <>
      <div className="bar">
        <h1>Matchups</h1>
        <div className="grow" />
        {formats.length > 1 && <select className="select" aria-label="Format" value={format} onChange={(e) => { setFormat(e.target.value); setSel(null); }}>{formats.map((f) => <option key={f} value={f}>{FORMATS[f]?.label ?? f}</option>)}</select>}
        {!sim && <label className="small bar" style={{ gap: 6 }}><input type="checkbox" checked={allVersions} onChange={(e) => setAllVersions(e.target.checked)} /><Term tip="Also count games played with older lists of each deck.">All versions</Term></label>}
        {!sim && <Hint tip="Which table the games were played on. Any includes games logged by hand."><select className="select" aria-label="Table help" value={assist} onChange={(e) => { setAssist(e.target.value); setSel(null); }}>
          <option value="">Any table help</option>
          <option value="rehearsal">Table help off</option>
          <option value="practice">Table help on</option>
        </select></Hint>}
        <Hint tip={SOURCES.find(([v]) => v === modes)?.[2]}><select className="select" aria-label="Results from" value={modes} onChange={(e) => setModes(e.target.value)}>{SOURCES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></Hint>
      </div>
      {modes === 'sim' && <SimGrid format={format} />}
      {modes === 'outside' && <OutsideGrid format={format} />}
      {!sim && data && (!data.rows.length || !data.columns.length) ? (
        <div className="card empty">No counted matches yet.</div>
      ) : !sim && data && (
        <div className="card scroll" style={{ padding: '8px 16px' }}>
          <table className="t" style={{ minWidth: 160 * (data.columns.length + 2) }}>
            <thead><tr><th style={{ width: 200 }} />{data.columns.map((c) => <th key={c.id}>{c.name}</th>)}<th><Term tip={FIELD_WIN_TIP}>Field</Term></th></tr></thead>
            <tbody>
              {data.rows.map((r) => (
                <tr key={r.deck.id}>
                  <th scope="row" style={{ fontWeight: 600 }}>{r.deck.name}</th>
                  {data.columns.map((c) => <Cell key={c.id} c={r.cells[c.id]} on={sel?.row === r.deck.id && sel.col === c.id} pick={() => setSel({ row: r.deck.id, col: c.id })} />)}
                  <td>{r.field ? <strong>{pct(r.field.winRate)}</strong> : <span className="muted">—</span>}{r.field && r.field.coverage < 0.999 && <div className="small muted"><Term tip={COVERAGE_TIP}>{pct(r.field.coverage)} of field</Term></div>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {!sim && cell && sel && data && <Detail c={cell} deck={sel.row} opp={sel.col} title={`${data.rows.find((r) => r.deck.id === sel.row)!.deck.name} vs ${data.columns.find((c) => c.id === sel.col)!.name}`} />}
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
      {enough ? <><strong style={{ fontSize: 15 }}>{pct(c.interval.p)}</strong> <span className="small muted">{rec(c.matches)}</span><div className="small muted"><Term tip={`95% likely range: ${Math.round(c.interval.lo * 100)}% to ${Math.round(c.interval.hi * 100)}%. More games narrow it.`}>{Math.round(c.interval.lo * 100)}–{Math.round(c.interval.hi * 100)}%</Term></div></> : <span className="small muted">{rec(c.matches)}</span>}
    </td>
  );
}

function Detail({ c, title, deck, opp }: { c: CellStats; title: string; deck: string; opp: string }) {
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
          {losses.map(([why, n]) => <div key={why}><span>{lossReasonLabel(why)}</span><i style={{ width: (n / max) * 160, background: why === 'Untagged' ? '#C9C6BD' : undefined }} /><span>{n}</span></div>)}
        </div>
      )}
      <MatchupNotes deck={deck} opp={opp} />
    </section>
  );
}

type NoteRow = Match & { date: string; score: string; result: string; mode: SessionMode; aDeckName: string; voice: VoiceNote[] };

/** Everything the team wrote or recorded about this matchup, newest first. Includes uncounted matches. */
function MatchupNotes({ deck, opp }: { deck: string; opp: string }) {
  const { data } = useApi<NoteRow[]>(`/notes/matchup?deck=${encodeURIComponent(deck)}&opp=${encodeURIComponent(opp)}`, [deck, opp]);
  if (!data?.length) return null;
  return (
    <div className="col" style={{ gap: 16 }}>
      <div className="small muted">Notes</div>
      {data.map((m) => (
        <div key={m.id} className="col" style={{ gap: 4 }}>
          <div className="small muted">
            {fmtDate(m.date)} · <span className={m.result === 'W' ? 'good' : m.result === 'L' ? 'warn' : ''}>{m.score}</span> · {m.aPlayer ?? 'Us'} vs {m.bPlayer ?? 'Them'} · {m.aDeckName}
            {!MODE_INFO[m.mode].isData && ' · not counted'}
            {!!m.lossReasons?.length && <> · {m.lossReasons.map(lossReasonLabel).join(', ')}</>}
          </div>
          {m.notes && <div style={{ whiteSpace: 'pre-wrap' }}>{m.notes}</div>}
          {m.games.filter((g) => g.note).map((g) => <div key={g.number} className="small" style={{ whiteSpace: 'pre-wrap' }}>G{g.number} {g.aOnPlay ? 'play' : 'draw'}, {g.winner === 'a' ? 'won' : g.winner === 'b' ? 'lost' : 'drew'}: {g.note}</div>)}
          {!!m.voice.length && <div className="bar" style={{ gap: 12 }}>{m.voice.map((n) => <span key={n.id} className="small muted bar" style={{ gap: 4 }}>{n.game ? `G${n.game}` : 'Match'} <Playback note={n} /></span>)}</div>}
        </div>
      ))}
    </div>
  );
}
