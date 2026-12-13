import { useEffect, useState } from 'react';
import { api } from '../api.ts';
import { matchResult } from '../../shared/analytics.ts';
import { MODE_INFO, type Game, type Match, type Session, type SessionMode } from '../../shared/model.ts';
import { fmtDate, go, Modal, today, useApi, useToast } from '../ui.tsx';
import type { Player, Question, VersionRef } from '../types.ts';

type SessionRow = Session & { matchCount: number; completeCount: number };
const MODE_OPTIONS: [SessionMode, string][] = [['controlled', 'Controlled test'], ['rehearsal', 'Rehearsal'], ['exploration', 'Exploration (not counted)']];

export function SessionsPage({ id }: { id?: string }) {
  return id ? <SessionView id={id} /> : <SessionList />;
}

function SessionList() {
  const { data, reload } = useApi<SessionRow[]>('/sessions');
  const [creating, setCreating] = useState(false);
  return (
    <>
      <div className="bar"><h1>Sessions</h1><div className="grow" /><button className="btn primary" onClick={() => setCreating(true)}>New session</button></div>
      {data && !data.length && <div className="card empty">No sessions yet.</div>}
      {!!data?.length && (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 900 }}>
          <table className="t">
            <thead><tr><th style={{ width: '14%' }}>Date</th><th>Session</th><th style={{ width: '22%' }}>Mode</th><th style={{ width: '12%' }}>Matches</th></tr></thead>
            <tbody>
              {data.map((s) => (
                <tr key={s.id} className="click" onClick={() => go('sessions', s.id)}>
                  <td>{fmtDate(s.date)}</td><td><a href={`#/sessions/${s.id}`} onClick={(e) => e.stopPropagation()} style={{ color: 'inherit', textDecoration: 'none' }}>{s.title}</a></td>
                  <td className={MODE_INFO[s.mode].isData ? '' : 'muted'}>{MODE_INFO[s.mode].label}</td><td>{s.completeCount}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {creating && <NewSession onClose={() => setCreating(false)} onDone={(sid) => { reload(); go('sessions', sid); }} />}
    </>
  );
}

function NewSession({ onClose, onDone }: { onClose: () => void; onDone: (id: string) => void }) {
  const qs = useApi<Question[]>('/questions');
  const [title, setTitle] = useState('');
  const [date, setDate] = useState(today());
  const [mode, setMode] = useState<SessionMode>('controlled');
  const [questionId, setQuestionId] = useState('');
  const [err, setErr] = useState('');
  const save = async () => {
    try { const s = await api<Session>('/sessions', { body: { title, date, mode, questionId } }); onDone(s.id); }
    catch (e: any) { setErr(e.message); }
  };
  return (
    <Modal title="New session" onClose={onClose}>
      <label className="field">Title<input className="input" value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Izzet vs Golgari" autoFocus /></label>
      <div className="bar">
        <label className="field"><span>Date</span><input className="input" type="date" value={date} onChange={(e) => setDate(e.target.value)} /></label>
        <label className="field grow">Mode<select className="select" value={mode} onChange={(e) => setMode(e.target.value as SessionMode)}>{MODE_OPTIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
      </div>
      {!!qs.data?.filter((q) => q.status === 'open' || q.status === 'testing').length && (
        <label className="field">Question<select className="select" value={questionId} onChange={(e) => setQuestionId(e.target.value)}><option value="">None</option>{qs.data.filter((q) => q.status === 'open' || q.status === 'testing').map((q) => <option key={q.id} value={q.id}>{q.title}</option>)}</select></label>
      )}
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" onClick={save}>Start</button></div>
    </Modal>
  );
}

function SessionView({ id }: { id: string }) {
  const s = useApi<Session & { matches: Match[] }>(`/sessions/${id}`);
  const versions = useApi<VersionRef[]>('/versions');
  const [adding, setAdding] = useState<Match | 'new' | null>(null);
  const toast = useToast();
  if (s.error) return <div className="card bad">{s.error}</div>;
  if (!s.data || !versions.data) return null;
  const vmap = new Map(versions.data.map((v) => [v.id, v]));
  const vname = (vid: string) => { const v = vmap.get(vid); return v ? `${v.deckName} v${v.number}` : '?'; };
  const matches = s.data.matches;
  const maxGames = Math.max(3, ...matches.map((m) => m.games.length));
  const setMode = async (mode: SessionMode) => { await api(`/sessions/${id}`, { method: 'PATCH', body: { mode } }); s.reload(); };
  const exclude = async (m: Match) => { await api(`/matches/${m.id}`, { method: 'PATCH', body: { modeOverride: m.modeOverride ? null : 'exploration' } }); s.reload(); };
  const remove = async (m: Match) => {
    if (!confirm('Delete this match?')) return;
    await api(`/matches/${m.id}`, { method: 'DELETE' }); s.reload(); toast('Deleted');
  };

  return (
    <>
      <div className="bar">
        <h1>{fmtDate(s.data.date)} · {s.data.title}</h1>
        <select className="select" aria-label="Mode" value={s.data.mode} onChange={(e) => setMode(e.target.value as SessionMode)} style={{ border: 'none', background: 'transparent', width: 'auto', padding: 0, color: MODE_INFO[s.data.mode].isData ? 'var(--good)' : 'var(--muted)' }}>
          {MODE_OPTIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
        </select>
        <div className="grow" />
        <button className="btn primary" onClick={() => setAdding('new')}>Add result</button>
      </div>
      {!matches.length ? <div className="card empty">No matches yet. Add a result, or play in the engine and it will appear here.</div> : (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 1000 }}>
          <table className="t">
            <thead><tr><th>Players</th>{Array.from({ length: maxGames }, (_, i) => <th key={i} style={{ width: 90 }}>G{i + 1}</th>)}<th style={{ width: 80 }}>Match</th><th style={{ width: 150 }} /></tr></thead>
            <tbody>
              {matches.map((m) => {
                const r = matchResult(m);
                const a = m.games.filter((g) => g.winner === 'a').length, b = m.games.filter((g) => g.winner === 'b').length;
                const excluded = m.modeOverride === 'exploration' && s.data!.mode !== 'exploration';
                return (
                  <tr key={m.id} style={excluded ? { color: 'var(--muted)' } : undefined}>
                    <td>
                      <div>{m.aPlayer ?? 'Us'} vs {m.bPlayer ?? 'Them'}</div>
                      <div className="small muted">{vname(m.aVersionId)} vs {vname(m.bVersionId)}{m.venue ? ` · ${m.venue}` : ''}{excluded ? ' · not counted' : ''}</div>
                    </td>
                    {Array.from({ length: maxGames }, (_, i) => {
                      const g = m.games[i];
                      return <td key={i}>{g ? <>{g.winner === 'a' ? 'W' : g.winner === 'b' ? 'L' : 'D'} <span className="muted small">{g.aOnPlay ? 'play' : 'draw'}</span>{g.lossReason && <div className="small muted">{g.lossReason}</div>}</> : ''}</td>;
                    })}
                    <td><strong className={r === 'a' ? 'good' : r === 'b' ? 'warn' : ''}>{a}–{b}</strong>{!m.complete && <div className="small muted">playing</div>}</td>
                    <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                      <button className="link small" onClick={() => setAdding(m)}>Edit</button>{' · '}
                      <button className="link small" onClick={() => exclude(m)}>{m.modeOverride ? 'Count' : "Don't count"}</button>{' · '}
                      <button className="link small" style={{ color: 'var(--bad)' }} onClick={() => remove(m)}>Delete</button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {adding && <MatchForm sessionId={id} match={adding === 'new' ? undefined : adding} versions={versions.data} last={matches.at(-1)} onClose={() => setAdding(null)} onDone={() => { setAdding(null); s.reload(); }} />}
    </>
  );
}

type GameDraft = { aOnPlay: boolean | null; winner: Game['winner'] | null; lossReason: string };

function MatchForm({ sessionId, match, versions, last, onClose, onDone }: { sessionId: string; match?: Match; versions: VersionRef[]; last?: Match; onClose: () => void; onDone: () => void }) {
  const players = useApi<Player[]>('/players');
  const ours = versions.filter((v) => v.kind === 'ours' && v.latest);
  const options = [...versions].sort((x, y) => Number(y.latest) - Number(x.latest) || x.deckName.localeCompare(y.deckName));
  const [a, setA] = useState(match?.aVersionId ?? last?.aVersionId ?? ours[0]?.id ?? '');
  const [b, setB] = useState(match?.bVersionId ?? last?.bVersionId ?? versions.find((v) => v.kind === 'gauntlet' && v.latest)?.id ?? '');
  const [aPlayer, setAPlayer] = useState(match?.aPlayer ?? '');
  const [bPlayer, setBPlayer] = useState(match?.bPlayer ?? '');
  const [venue, setVenue] = useState(match?.venue ?? '');
  const [games, setGames] = useState<GameDraft[]>(match?.games.map((g) => ({ aOnPlay: g.aOnPlay, winner: g.winner, lossReason: g.lossReason ?? '' })) ?? [{ aOnPlay: null, winner: null, lossReason: '' }, { aOnPlay: null, winner: null, lossReason: '' }]);
  const [err, setErr] = useState('');
  const toast = useToast();

  const set = (i: number, patch: Partial<GameDraft>) => setGames((gs) => gs.map((g, j) => (j === i ? { ...g, ...patch } : g)).map((g, j, all) => {
    // The loser of a game usually chooses to be on the play next game: suggest it.
    if (j === i + 1 && patch.winner && g.aOnPlay === null && all[i].winner !== 'draw') return { ...g, aOnPlay: all[i].winner === 'b' };
    return g;
  }));
  const done = games.filter((g) => g.winner);
  const aw = done.filter((g) => g.winner === 'a').length, bw = done.filter((g) => g.winner === 'b').length;
  // At 1–1, open a third game with the game-2 loser on the play.
  useEffect(() => {
    if (games.length === 2 && aw === 1 && bw === 1) setGames((gs) => (gs.length === 2 ? [...gs, { aOnPlay: gs[1].winner === 'b', winner: null, lossReason: '' }] : gs));
  }, [aw, bw, games.length]);

  const save = async () => {
    setErr('');
    const played = games.filter((g) => g.winner !== null);
    if (played.some((g) => g.aOnPlay === null)) { setErr('Mark who was on the play in each game.'); return; }
    // Keep engine data (turns, seeds) and an unfinished match's state when editing.
    const body = { sessionId, aVersionId: a, bVersionId: b, aPlayer, bPlayer, venue, complete: match?.complete ?? true, games: played.map((g, i) => ({ ...(match?.games[i] ?? {}), aOnPlay: g.aOnPlay, winner: g.winner, lossReason: g.lossReason.trim() || undefined })) };
    try {
      if (match) await api(`/matches/${match.id}`, { method: 'PATCH', body });
      else await api('/matches', { body });
      for (const n of [aPlayer, bPlayer]) if (n.trim() && !players.data?.some((p) => p.name.toLowerCase() === n.trim().toLowerCase())) await api('/players', { body: { name: n } });
      toast('Saved'); onDone();
    } catch (e: any) { setErr(e.message); }
  };

  const pick = (on: boolean, label: string, click: () => void) => <button type="button" className={`btn small ${on ? 'on' : ''}`} onClick={click}>{label}</button>;
  return (
    <Modal title={match ? 'Edit result' : 'Add result'} onClose={onClose}>
      <datalist id="players">{players.data?.map((p) => <option key={p.id} value={p.name} />)}</datalist>
      <div className="bar">
        <label className="field grow">Us<select className="select" value={a} onChange={(e) => setA(e.target.value)}>{options.map((v) => <option key={v.id} value={v.id}>{v.deckName} v{v.number}</option>)}</select></label>
        <label className="field" style={{ width: 140 }}>Pilot<input className="input" list="players" value={aPlayer} onChange={(e) => setAPlayer(e.target.value)} /></label>
      </div>
      <div className="bar">
        <label className="field grow">Them<select className="select" value={b} onChange={(e) => setB(e.target.value)}>{options.map((v) => <option key={v.id} value={v.id}>{v.deckName} v{v.number}</option>)}</select></label>
        <label className="field" style={{ width: 140 }}>Pilot<input className="input" list="players" value={bPlayer} onChange={(e) => setBPlayer(e.target.value)} /></label>
      </div>
      <div className="col" style={{ gap: 8 }}>
        {games.map((g, i) => (
          <div key={i} className="bar" style={{ gap: 8 }}>
            <span style={{ width: 28 }}>G{i + 1}</span>
            {pick(g.aOnPlay === true, 'Play', () => set(i, { aOnPlay: true }))}
            {pick(g.aOnPlay === false, 'Draw', () => set(i, { aOnPlay: false }))}
            <span style={{ width: 12 }} />
            {pick(g.winner === 'a', 'W', () => set(i, { winner: 'a' }))}
            {pick(g.winner === 'b', 'L', () => set(i, { winner: 'b' }))}
            {pick(g.winner === 'draw', 'D', () => set(i, { winner: 'draw' }))}
            {g.winner && g.winner !== 'draw' && <input className="input grow" style={{ height: 32, minWidth: 120 }} placeholder="Why the loser lost" value={g.lossReason} onChange={(e) => set(i, { lossReason: e.target.value })} aria-label={`Game ${i + 1} loss reason`} />}
          </div>
        ))}
        {games.length < 5 && <button className="link small" style={{ alignSelf: 'flex-start' }} onClick={() => setGames((gs) => [...gs, { aOnPlay: null, winner: null, lossReason: '' }])}>Add game</button>}
      </div>
      <label className="field">Where<select className="select" value={venue} onChange={(e) => setVenue(e.target.value)}><option value="">—</option><option>MTGO</option><option>Arena</option><option>Paper</option></select></label>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" onClick={save} disabled={!a || !b || !done.length}>Save</button></div>
    </Modal>
  );
}
