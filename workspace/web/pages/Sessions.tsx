import { testingWindow, type TourEvent } from '../../shared/events.ts';
import { useEffect, useState } from 'react';
import { api, apiBytes } from '../api.ts';
import { matchResult } from '../../shared/analytics.ts';
import { FORMATS } from '../../shared/legality.ts';
import { LOSS_REASONS, lossReasonLabel, MODE_INFO, questionFormat, type Game, type Match, type Session, type SessionMode, type VoiceNote } from '../../shared/model.ts';
import { Explainer, fmtDate, go, Hint, Modal, Term, today, useApi, useToast } from '../ui.tsx';
import { Mic, Playback, useMeta } from '../voice.tsx';
import { useMe } from '../auth.tsx';
import { useFormat } from '../format.tsx';
import type { DeckSummary, Player, Question, VersionRef } from '../types.ts';

type SessionRow = Session & { matchCount: number; completeCount: number; formats?: string[] };
const MODE_OPTIONS: [SessionMode, string][] = [['counted', 'Counted'], ['controlled', 'Question test'], ['ladder', 'MTGO / Arena'], ['tournament', 'Tournament'], ['rehearsal', 'Mock tournament'], ['exploration', 'Not counted']];
/** Matches as the session endpoint returns them, with deck names filled in. */
type MatchRow = Match & { aDeckName: string; bDeckName: string; canChange?: boolean; replayUrl?: string; canSetReplayAccess?: boolean };

export function SessionsPage({ id, sub }: { id?: string; sub?: string }) {
  if (id === 'event' && sub) return <SessionList eventId={sub} />;
  return id ? <SessionView id={id} /> : <SessionList />;
}

/** With `eventId`, only sessions in that event's testing window and format. */
function SessionList({ eventId }: { eventId?: string }) {
  const all = useApi<SessionRow[]>('/sessions');
  const ev = useApi<{ event: TourEvent }>(eventId ? `/events/${eventId}` : null, [eventId]).data?.event;
  const win = ev && testingWindow(ev);
  const { format } = useFormat();
  // A session shows under its own format; one made by hand, under each format it has matches in (an empty one, under every format).
  const inFormat = (s: SessionRow, f: string) => (s.format ? s.format === f : !s.formats?.length || s.formats.includes(f));
  const data = eventId ? (ev && all.data?.filter((s) => s.date >= win!.from && s.date <= win!.to && inFormat(s, ev.format))) : all.data?.filter((s) => inFormat(s, format));
  const reload = all.reload;
  const versions = useApi<VersionRef[]>('/versions');
  const [creating, setCreating] = useState(false);
  const [logging, setLogging] = useState(false);
  const toast = useToast();
  const exportCsv = async () => {
    try {
      const url = URL.createObjectURL(await (await apiBytes('/export/matches.csv')).blob());
      const a = document.createElement('a');
      a.href = url; a.download = `matches-${today()}.csv`; a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (e: any) { toast(e.message); }
  };
  return (
    <>
      <div className="bar">
        <h1>Matches</h1><div className="grow" />
        {!!data?.length && <button className="btn ghost" onClick={exportCsv}>Export</button>}
        <button className="btn" onClick={() => setCreating(true)}>New session</button>
        <button className="btn primary" onClick={() => setLogging(true)} disabled={!versions.data}>Log match</button>
      </div>
      {ev && win && (
        <div className="bar"><span className="chip">Testing for {ev.name} · {fmtDate(win.from)} – {fmtDate(win.to)}<button aria-label="Show all sessions" onClick={() => go('sessions')}>×</button></span></div>
      )}
      {data && !data.length && !eventId && (
        <Explainer title="Every match the team plays.">
          Games started from Play land here on their own. Log the ones you play on Arena, MTGO or paper. Matches are grouped into sessions: a test night, a league, a mock tournament. Sessions marked Not counted are kept but left out of win rates.
        </Explainer>
      )}
      {!!data?.length && (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 900 }}>
          <table className="t stack lead2">
            <thead><tr><th style={{ width: '14%' }}>Date</th><th><Term tip="A group of matches: a test night, a league, a mock tournament.">Session</Term></th><th style={{ width: '22%' }}>Mode</th><th style={{ width: '12%' }}>Matches</th></tr></thead>
            <tbody>
              {data.map((s) => (
                <tr key={s.id} className="click" onClick={() => go('sessions', s.id)}>
                  <td>{fmtDate(s.date)}</td><td><a href={`#/sessions/${s.id}`} onClick={(e) => e.stopPropagation()} style={{ color: 'inherit', textDecoration: 'none' }}>{s.title}</a></td>
                  <td className={MODE_INFO[s.mode].isData ? '' : 'muted'}><Term tip={MODE_INFO[s.mode].tip}>{MODE_INFO[s.mode].label}</Term></td><td>{s.completeCount}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {creating && <NewSession onClose={() => setCreating(false)} onDone={(sid) => { reload(); go('sessions', sid); }} />}
      {logging && versions.data && <MatchForm versions={versions.data} onClose={() => setLogging(false)} onDone={() => { setLogging(false); reload(); }} />}
    </>
  );
}

function NewSession({ onClose, onDone }: { onClose: () => void; onDone: (id: string) => void }) {
  const { format } = useFormat();
  const open = useApi<Question[]>('/questions').data?.filter((q) => (q.status === 'open' || q.status === 'testing') && questionFormat(q) === format);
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
        <label className="field grow">Mode<Hint tip={MODE_INFO[mode].tip}><select className="select" value={mode} onChange={(e) => setMode(e.target.value as SessionMode)}>{MODE_OPTIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></Hint></label>
      </div>
      {!!open?.length && (
        <label className="field">Question<select className="select" value={questionId} onChange={(e) => setQuestionId(e.target.value)}><option value="">None</option>{open.map((q) => <option key={q.id} value={q.id}>{q.title}</option>)}</select></label>
      )}
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" onClick={save}>Start</button></div>
    </Modal>
  );
}

function SessionView({ id }: { id: string }) {
  const s = useApi<Session & { matches: MatchRow[]; canSetMode?: boolean }>(`/sessions/${id}`);
  const versions = useApi<VersionRef[]>('/versions');
  const [adding, setAdding] = useState<Match | 'new' | null>(null);
  const toast = useToast();
  if (s.error) return <div className="card bad">{s.error}</div>;
  if (!s.data || !versions.data) return null;
  const matches = s.data.matches;
  const maxGames = Math.max(3, ...matches.map((m) => m.games.length));
  const setMode = async (mode: SessionMode) => {
    // Matches marked one by one keep their own setting; the rest follow the session.
    const n = matches.filter((m) => !m.modeOverride).length;
    if (n && !confirm(`Change this session to ${MODE_INFO[mode].label}? This changes how ${n} ${n === 1 ? 'match counts' : 'matches count'}.`)) return;
    try { await api(`/sessions/${id}`, { method: 'PATCH', body: { mode } }); } catch (e: any) { toast(e.message); }
    s.reload();
  };
  const exclude = async (m: Match) => { await api(`/matches/${m.id}`, { method: 'PATCH', body: { modeOverride: m.modeOverride ? null : 'exploration' } }); s.reload(); };
  const setAccess = async (m: Match) => {
    await api(`/matches/${m.id}/replay-access`, { method: 'PUT', body: { access: m.replayAccess === 'players' ? 'team' : 'players' } }); s.reload();
  };
  const remove = async (m: Match) => {
    if (!confirm('Delete this match?')) return;
    await api(`/matches/${m.id}`, { method: 'DELETE' }); s.reload(); toast('Deleted');
  };

  return (
    <>
      <div className="bar">
        <h1>{fmtDate(s.data.date)} · {s.data.title}</h1>
        <Hint tip={MODE_INFO[s.data.mode].tip}><select className="select" aria-label="Mode" value={s.data.mode} disabled={s.data.canSetMode === false} onChange={(e) => setMode(e.target.value as SessionMode)} style={{ border: 'none', background: 'transparent', width: 'auto', padding: 0, color: MODE_INFO[s.data.mode].isData ? 'var(--good)' : 'var(--muted)' }}>
          {MODE_OPTIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
        </select></Hint>
        <div className="grow" />
        <button className="btn primary" onClick={() => setAdding('new')}>Add result</button>
      </div>
      {!matches.length ? <div className="card empty">No matches yet. Add a result, or play in the engine and it will appear here.</div> : (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 1000 }}>
          <table className="t stack">
            <thead><tr><th>Players</th>{Array.from({ length: maxGames }, (_, i) => <th key={i} style={{ width: 90 }}>G{i + 1}</th>)}<th style={{ width: 80 }}>Match</th><th style={{ width: 150 }} /></tr></thead>
            <tbody>
              {matches.map((m) => {
                const r = matchResult(m);
                const a = m.games.filter((g) => g.winner === 'a').length, b = m.games.filter((g) => g.winner === 'b').length;
                const excluded = m.modeOverride === 'exploration' && s.data!.mode !== 'exploration';
                const notes = [...m.games.filter((g) => g.note).map((g) => `G${g.number}: ${g.note}`), m.notes].filter(Boolean);
                return (
                  <tr key={m.id} style={excluded ? { color: 'var(--muted)' } : undefined}>
                    <td>
                      <div>{m.aPlayer ?? 'Us'} vs {m.bPlayer ?? 'Them'}</div>
                      <div className="small muted">{m.aDeckName} vs {m.bDeckName}{m.venue ? ` · ${m.venue}` : ''}{excluded ? ' · not counted' : ''}</div>
                      {!!m.lossReasons?.length && <div className="small warn">{m.lossReasons.map(lossReasonLabel).join(', ')}</div>}
                      {notes.map((n, i) => <div key={i} className="small" style={{ whiteSpace: 'pre-wrap', marginTop: 4 }}>{n}</div>)}
                    </td>
                    {Array.from({ length: maxGames }, (_, i) => {
                      const g = m.games[i];
                      return <td key={i}>{g ? <>{g.winner === 'a' ? 'W' : g.winner === 'b' ? 'L' : 'D'} <span className="muted small">{g.aOnPlay ? 'play' : 'draw'}</span>{g.lossReason && <div className="small muted">{lossReasonLabel(g.lossReason)}</div>}</> : ''}</td>;
                    })}
                    <td><strong className={r === 'a' ? 'good' : r === 'b' ? 'warn' : ''}>{a}–{b}</strong>{!m.complete && <div className="small muted">playing</div>}</td>
                    <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                      {m.replayUrl && <div>
                        <a className="link small" href={m.replayUrl} target="_blank" rel="noopener">Watch</a>
                        {m.canSetReplayAccess && <>{' · '}<Hint tip={m.replayAccess === 'players' ? 'Only the two players can watch this replay. Click to let the team watch.' : 'Teammates can watch this replay with both hands shown. Click to keep it to the two players.'}><button className="link small" onClick={() => setAccess(m)}>{m.replayAccess === 'players' ? 'Replay: players only' : 'Replay: team sees both hands'}</button></Hint></>}
                      </div>}
                      {m.canChange !== false && <>
                      <button className="link small" onClick={() => setAdding(m)}>Edit</button>{' · '}
                      <Hint tip={m.modeOverride ? 'Put this match back into win rates.' : 'Keep this match, but leave it out of win rates.'}><button className="link small" onClick={() => exclude(m)}>{m.modeOverride ? 'Count' : "Don't count"}</button></Hint>{' · '}
                      <button className="link small" style={{ color: 'var(--bad)' }} onClick={() => remove(m)}>Delete</button>
                    </>}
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

type GameDraft = { aOnPlay: boolean | null; winner: Game['winner'] | null; note: string; lossReason?: string };
const blankGame = (): GameDraft => ({ aOnPlay: null, winner: null, note: '' });
const PILOT_KEY = 'cw.pilot', VENUE_KEY = 'cw.venue';

/**
 * Add or edit a match. Without a session, the match is logged as a ladder result for its date.
 * The opponent's deck is typed by name; a new name registers it as a gauntlet deck with no list.
 */
export function MatchForm({ sessionId, match, versions, last, onClose, onDone }: { sessionId?: string; match?: Match; versions: VersionRef[]; last?: Match; onClose: () => void; onDone: () => void }) {
  const players = useApi<Player[]>('/players');
  const decks = useApi<DeckSummary[]>('/decks');
  const meta = useMeta();
  const me = useMe();
  // Any deck can be ours in a match; focus decks and newest lists first.
  const ours = [...versions].sort((x, y) => Number(y.focus) - Number(x.focus) || Number(y.latest) - Number(x.latest) || x.deckName.localeCompare(y.deckName) || y.number - x.number);
  const [a, setA] = useState(match?.aVersionId ?? last?.aVersionId ?? ours[0]?.id ?? '');
  const [aPlayer, setAPlayer] = useState(match?.aPlayer ?? (match ? '' : last?.aPlayer ?? me?.name ?? localStorage.getItem(PILOT_KEY) ?? ''));
  const [bDeck, setBDeck] = useState('');
  const aFormat = versions.find((v) => v.id === a)?.format;
  const manyFormats = new Set(ours.map((v) => v.format)).size > 1;
  const [bPlayer, setBPlayer] = useState(match?.bPlayer ?? '');
  const [venue, setVenue] = useState(match?.venue ?? (match ? '' : localStorage.getItem(VENUE_KEY) ?? (sessionId ? '' : 'MTGO')));
  const [date, setDate] = useState(today());
  const [games, setGames] = useState<GameDraft[]>(match?.games.map((g) => ({ aOnPlay: g.aOnPlay, winner: g.winner, note: g.note ?? '', lossReason: g.lossReason })) ?? [blankGame(), blankGame()]);
  const [reasons, setReasons] = useState<string[]>(match?.lossReasons ?? []);
  const [notes, setNotes] = useState(match?.notes ?? '');
  const [voice, setVoice] = useState<VoiceNote[]>([]);
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  const toast = useToast();

  // Fill the opponent's deck name once decks load: the match's deck, or the last opponent in this session.
  const deckNames = new Map(decks.data?.map((d) => [d.id, d.name]));
  const versionDeck = new Map(versions.map((v) => [v.id, v.deckId]));
  const initialOpp = (m?: Match) => m && deckNames.get((m.bVersionId && versionDeck.get(m.bVersionId)) || m.bDeckId || '');
  useEffect(() => {
    if (decks.data && !bDeck) setBDeck(initialOpp(match) ?? (sessionId ? initialOpp(last) : '') ?? '');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [decks.data]);
  useEffect(() => { if (match) api<VoiceNote[]>(`/voice?matchId=${match.id}`).then(setVoice).catch(() => {}); }, [match]);

  const set = (i: number, patch: Partial<GameDraft>) => setGames((gs) => gs.map((g, j) => (j === i ? { ...g, ...patch } : g)).map((g, j, all) => {
    // The loser of a game usually chooses to be on the play next game: suggest it.
    if (j === i + 1 && patch.winner && g.aOnPlay === null && all[i].winner !== 'draw') return { ...g, aOnPlay: all[i].winner === 'b' };
    return g;
  }));
  const done = games.filter((g) => g.winner);
  const aw = done.filter((g) => g.winner === 'a').length, bw = done.filter((g) => g.winner === 'b').length;
  // At 1–1, open a third game with the game-2 loser on the play.
  useEffect(() => {
    if (games.length === 2 && aw === 1 && bw === 1) setGames((gs) => (gs.length === 2 ? [...gs, { ...blankGame(), aOnPlay: gs[1].winner === 'b' }] : gs));
  }, [aw, bw, games.length]);

  const save = async () => {
    setErr('');
    const played = games.filter((g) => g.winner !== null);
    if (played.some((g) => g.aOnPlay === null)) { setErr('Mark who was on the play in each game.'); return; }
    if (!bDeck.trim()) { setErr("Name the opponent's deck."); return; }
    const lostAny = played.some((g) => g.winner === 'b');
    const body = {
      ...(sessionId ? { sessionId } : { ladder: true, date }),
      aVersionId: a, bDeck: bDeck.trim(), aPlayer, bPlayer, venue, complete: match?.complete ?? true,
      games: played.map((g) => ({ aOnPlay: g.aOnPlay, winner: g.winner, note: g.note, lossReason: g.lossReason })),
      lossReasons: lostAny ? reasons : [], notes, voiceIds: voice.map((v) => v.id),
    };
    setBusy(true);
    try {
      if (match) await api(`/matches/${match.id}`, { method: 'PATCH', body });
      else await api('/matches', { body });
      for (const n of [aPlayer, bPlayer]) if (n.trim() && !players.data?.some((p) => p.name.toLowerCase() === n.trim().toLowerCase())) await api('/players', { body: { name: n } });
      if (aPlayer.trim()) localStorage.setItem(PILOT_KEY, aPlayer.trim());
      if (venue) localStorage.setItem(VENUE_KEY, venue);
      toast('Saved'); onDone();
    } catch (e: any) { setErr(e.message); } finally { setBusy(false); }
  };

  const pick = (on: boolean, label: string, click: () => void) => <button type="button" className={`btn small ${on ? 'on' : ''}`} onClick={click}>{label}</button>;
  const recordable = !!meta?.voice;
  // Recordings made in this form that never got attached to a saved match are deleted on close.
  const close = () => {
    for (const n of voice) if (!n.matchId) api(`/voice/${n.id}`, { method: 'DELETE' }).catch(() => {});
    onClose();
  };
  const onNote = (n: VoiceNote) => setVoice((vs) => [...vs, n]);
  const dropNote = async (n: VoiceNote) => { try { await api(`/voice/${n.id}`, { method: 'DELETE' }); setVoice((vs) => vs.filter((x) => x.id !== n.id)); } catch (e: any) { setErr(e.message); } };
  const notesFor = (game: number) => voice.filter((n) => n.game === game);
  const clips = (game: number) => !!notesFor(game).length && (
    <div className="bar" style={{ gap: 12, paddingLeft: 36 }}>
      {notesFor(game).map((n) => <span key={n.id} className="bar" style={{ gap: 6 }}><Playback note={n} /><button type="button" className="link small muted" onClick={() => dropNote(n)} aria-label="Delete recording">×</button></span>)}
    </div>
  );

  return (
    <Modal title={match ? 'Edit result' : sessionId ? 'Add result' : 'Log match'} onClose={close}>
      <datalist id="players">{players.data?.map((p) => <option key={p.id} value={p.name} />)}</datalist>
      {/* The opponent is looked up in our deck's format, so only those names are suggested. */}
      <datalist id="decks">{decks.data?.filter((d) => !d.archived && d.format === (aFormat ?? d.format)).map((d) => <option key={d.id} value={d.name} />)}</datalist>
      <div className="bar">
        <label className="field grow">Us<select className="select" value={a} onChange={(e) => setA(e.target.value)}>{ours.map((v) => <option key={v.id} value={v.id}>{v.deckName}{v.variant ? ` · ${v.variant}` : ''} v{v.number}{manyFormats && v.format ? ` · ${FORMATS[v.format]?.label ?? v.format}` : ''}</option>)}</select></label>
        <label className="field" style={{ width: 150 }}>Pilot<input className="input" list="players" value={aPlayer} onChange={(e) => setAPlayer(e.target.value)} /></label>
      </div>
      <div className="bar">
        <label className="field grow">Them<input className="input" list="decks" value={bDeck} onChange={(e) => setBDeck(e.target.value)} placeholder="Izzet Prowess" autoFocus={!match} /></label>
        <label className="field" style={{ width: 150 }}>Opponent<input className="input" list="players" value={bPlayer} onChange={(e) => setBPlayer(e.target.value)} /></label>
      </div>
      <div className="col" style={{ gap: 8 }}>
        {games.map((g, i) => (
          <div key={i} className="col" style={{ gap: 6 }}>
            <div className="bar" style={{ gap: 8 }}>
              <span style={{ width: 28 }}>G{i + 1}</span>
              {pick(g.aOnPlay === true, 'Play', () => set(i, { aOnPlay: true }))}
              {pick(g.aOnPlay === false, 'Draw', () => set(i, { aOnPlay: false }))}
              <span style={{ width: 8 }} />
              {pick(g.winner === 'a', 'W', () => set(i, { winner: 'a' }))}
              {pick(g.winner === 'b', 'L', () => set(i, { winner: 'b' }))}
              {pick(g.winner === 'draw', 'D', () => set(i, { winner: 'draw' }))}
              <input className="input grow" style={{ height: 32, minWidth: 140 }} value={g.note} onChange={(e) => set(i, { note: e.target.value })} aria-label={`Game ${i + 1} notes`} />
              {recordable && <Mic game={i + 1} matchId={match?.id} onNote={onNote} onError={setErr} />}
            </div>
            {clips(i + 1)}
          </div>
        ))}
        {games.length < 5 && <button className="link small" style={{ alignSelf: 'flex-start' }} onClick={() => setGames((gs) => [...gs, blankGame()])}>Add game</button>}
      </div>
      {done.some((g) => g.winner === 'b') && (
        <div className="bar" style={{ gap: 6 }} role="group" aria-label="Why we lost">
          {LOSS_REASONS.map((r) => pick(reasons.includes(r), r, () => setReasons((rs) => (rs.includes(r) ? rs.filter((x) => x !== r) : [...rs, r]))))}
        </div>
      )}
      <div className="col" style={{ gap: 6 }}>
        <div className="bar" style={{ gap: 8, alignItems: 'flex-start' }}>
          <textarea className="textarea grow" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={3} placeholder="Takeaways" aria-label="Takeaways" value={notes} onChange={(e) => setNotes(e.target.value)} />
          {recordable && <Mic game={0} matchId={match?.id} onNote={onNote} onError={setErr} />}
        </div>
        {clips(0)}
      </div>
      <div className="bar">
        {!sessionId && <label className="field"><span>Date</span><input className="input" type="date" value={date} onChange={(e) => setDate(e.target.value)} /></label>}
        <label className="field">Where<select className="select" value={venue} onChange={(e) => setVenue(e.target.value)}><option value="">—</option><option>MTGO</option><option>Arena</option><option>Paper</option></select></label>
      </div>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" onClick={save} disabled={busy || !a || !bDeck.trim() || !done.length}>Save</button></div>
    </Modal>
  );
}
