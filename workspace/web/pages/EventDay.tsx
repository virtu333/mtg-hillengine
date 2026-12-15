/**
 * Event day, built for a phone: start the event you are at, then log each round in a few taps.
 * Rounds are tournament matches in the event's session, so they count in Matchups like any match.
 */
import { useEffect, useMemo, useState } from 'react';
import { api } from '../api.ts';
import { useMe } from '../auth.tsx';
import { addDays, KIND_LABEL, type EventKind, type TourEvent } from '../../shared/events.ts';
import { matchResult } from '../../shared/analytics.ts';
import { go, Modal, today, useApi, useToast } from '../ui.tsx';
import type { DeckSummary, Match, VersionRef } from '../types.ts';

const FORMATS: [string, string][] = [['standard', 'Standard'], ['pioneer', 'Pioneer'], ['modern', 'Modern'], ['limited', 'Limited']];
const KINDS: EventKind[] = ['local', 'national', 'arena', 'mtgo'];
const deckKey = (eventId: string) => `eventDeck:${eventId}`;

/** Events on today, yours first. Shown at the top of the Events list. */
export function TodayCard({ events, me, onStart }: { events: TourEvent[]; me?: string; onStart: (e: TourEvent) => void }) {
  const t = today();
  const on = events.filter((e) => e.start <= t && (e.end || e.start) >= t)
    .sort((a, b) => Number(!!(me && b.people[me])) - Number(!!(me && a.people[me])));
  if (!on.length) return null;
  return (
    <div className="col" style={{ gap: 8 }}>
      {on.slice(0, 2).map((e) => (
        <div key={e.id} className="card ev-today">
          <div className="small muted">Today</div>
          <div><a href={`#/events/${e.id}`} style={{ color: 'inherit', fontWeight: 600 }}>{e.name}</a>
            <div className="small muted">{[e.place, me && e.people[me] === 'going' ? "you're going" : ''].filter(Boolean).join(' · ')}</div></div>
          <button className="btn primary ev-big" onClick={() => onStart(e)}>I'm playing</button>
        </div>
      ))}
    </div>
  );
}

/** Add the event you are at: a name and a few taps. You are marked as going. */
export function QuickAdd({ onClose, onPaste }: { onClose: () => void; onPaste: () => void }) {
  const [name, setName] = useState('');
  const [when, setWhen] = useState<'today' | 'tomorrow' | 'pick'>('today');
  const [date, setDate] = useState(today());
  const [format, setFormat] = useState('standard');
  const [kind, setKind] = useState<EventKind>('local');
  const [place, setPlace] = useState('');
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  const start = when === 'today' ? today() : when === 'tomorrow' ? addDays(today(), 1) : date;
  const save = async () => {
    setErr(''); setBusy(true);
    try {
      const e = await api<TourEvent>('/events', { method: 'POST', body: { name, start, format, kind, place, going: true } });
      onClose(); go('events', e.id, 'day');
    } catch (x: any) { setErr(x.message); setBusy(false); }
  };
  const chips = <T extends string>(opts: [T, string][], v: T, set: (v: T) => void) => (
    <div className="ev-chips">{opts.map(([k, l]) => <button key={k} type="button" className={`ev-chip ${v === k ? 'on' : ''}`} aria-pressed={v === k} onClick={() => set(k)}>{l}</button>)}</div>
  );
  return (
    <Modal title="Event I'm at" onClose={onClose} sheet>
      <label className="field">Name<input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="Friday Standard at Galaxy Games" autoFocus /></label>
      <div className="field">When{chips([['today', 'Today'], ['tomorrow', 'Tomorrow'], ['pick', 'Pick a date']], when, setWhen)}
        {when === 'pick' && <input className="input" type="date" value={date} onChange={(e) => setDate(e.target.value)} />}</div>
      <div className="field">Format{chips(FORMATS, format, setFormat)}</div>
      <div className="field">Kind{chips(KINDS.map((k) => [k, KIND_LABEL[k]] as [EventKind, string]), kind, setKind)}</div>
      <label className="field">Where <span className="muted">(optional)</span><input className="input" value={place} onChange={(e) => setPlace(e.target.value)} placeholder="Store or city" /></label>
      <button className="link small" style={{ alignSelf: 'flex-start' }} onClick={onPaste}>Paste a link or screenshot instead</button>
      {err && <div className="bad">{err}</div>}
      <button className="btn primary ev-big" disabled={busy || !name.trim()} onClick={save}>Start logging</button>
    </Modal>
  );
}

interface Detail { event: TourEvent; lists: { pilot: string; versionId?: string }[]; session: string | null }

const versionLabel = (v?: VersionRef) => (v ? `${v.variant ? `${v.variant} · ` : ''}v${v.number}` : '');

/** The event-day screen: your deck, your record, your rounds. */
export function EventDay({ id }: { id: string }) {
  const me = useMe()?.name;
  const toast = useToast();
  const detail = useApi<Detail>(`/events/${id}`);
  const versions = useApi<VersionRef[]>('/versions');
  const decks = useApi<DeckSummary[]>('/decks');
  const [session, setSession] = useState<string | null>(null);
  useEffect(() => { if (detail.data) setSession(detail.data.session); }, [detail.data]);
  const matches = useApi<Match[]>(session ? `/matches?sessionId=${session}` : null, [session]);
  const [deck, setDeck] = useState(() => localStorage.getItem(deckKey(id)) ?? '');
  const [changing, setChanging] = useState(false);
  const [round, setRound] = useState<Match | 'new' | null>(null);
  const [finishing, setFinishing] = useState(false);

  const e = detail.data?.event;
  const mine = useMemo(() => (matches.data ?? []).filter((m) => m.aPlayer === me).sort((a, b) => a.createdAt.localeCompare(b.createdAt)), [matches.data, me]);
  const inFormat = useMemo(() => (versions.data ?? []).filter((v) => v.format === e?.format)
    .sort((x, y) => Number(y.focus) - Number(x.focus) || Number(y.latest) - Number(x.latest) || x.deckName.localeCompare(y.deckName) || y.number - x.number), [versions.data, e?.format]);
  // Your deck: what you picked here, else your last round, your list for the event, or the top focus deck.
  const chosen = inFormat.find((v) => v.id === deck)
    ?? inFormat.find((v) => v.id === mine.at(-1)?.aVersionId)
    ?? inFormat.find((v) => v.id === detail.data?.lists.find((l) => l.pilot === me)?.versionId)
    ?? inFormat.find((v) => v.latest);
  const deckName = new Map((decks.data ?? []).map((d) => [d.id, d.name]));
  const versionDeck = new Map((versions.data ?? []).map((v) => [v.id, v.deckId]));
  const oppName = (m: Match) => deckName.get((m.bVersionId && versionDeck.get(m.bVersionId)) || m.bDeckId || '') ?? '';
  const results = mine.filter((m) => m.complete).map(matchResult);
  const record = [results.filter((r) => r === 'a').length, results.filter((r) => r === 'b').length, results.filter((r) => r === 'draw').length];
  const recordText = `${record[0]}–${record[1]}${record[2] ? `–${record[2]}` : ''}`;

  if (detail.error) return <div className="card bad">{detail.error}</div>;
  if (!e || !versions.data) return null;
  const pick = (v: string) => { setDeck(v); localStorage.setItem(deckKey(id), v); setChanging(false); };
  const ensureSession = async () => session ?? (await api<{ id: string }>(`/events/${id}/session`, { method: 'POST' }).then((s) => { setSession(s.id); return s.id; }));

  return (
    <div className="col ev-day">
      <div className="small"><a href={`#/events/${id}`}>‹ {e.name}</a></div>
      <div className="card">
        <div className="small muted">Playing</div>
        {!changing && <div className="bar" style={{ gap: 8 }}>
          {chosen ? <span><b>{chosen.deckName}</b> <span className="muted small">{versionLabel(chosen)}</span></span> : <span className="muted">No {e.format} deck yet</span>}
          <div className="grow" />
          <button className="link small" onClick={() => setChanging(true)}>Change</button>
        </div>}
        {changing && <select className="select" value={chosen?.id ?? ''} onChange={(x) => pick(x.target.value)} aria-label="Deck" autoFocus>
          {inFormat.map((v) => <option key={v.id} value={v.id}>{v.deckName} · {versionLabel(v)}{v.latest ? '' : ' (older)'}</option>)}
        </select>}
      </div>
      {mine.length > 0 && <div className="bar" style={{ alignItems: 'baseline', gap: 10 }}><span className="ev-record">{recordText}</span><span className="muted">after {mine.length} round{mine.length === 1 ? '' : 's'}</span></div>}
      {mine.length > 0 && (
        <div className="card" style={{ padding: '2px 16px' }}>
          {mine.map((m, i) => {
            const r = matchResult(m);
            const w = m.games.filter((g) => g.winner === 'a').length, l = m.games.filter((g) => g.winner === 'b').length;
            return (
              <button key={m.id} className="ev-round" onClick={() => setRound(m)}>
                <span className="muted">{i + 1}</span><span>{oppName(m)}</span><span className="muted small">{w}–{l}</span>
                <span className={r === 'a' ? 'good' : r === 'b' ? 'bad' : 'muted'} style={{ fontWeight: 600 }}>{r === 'a' ? 'W' : r === 'b' ? 'L' : 'D'}</span>
              </button>
            );
          })}
        </div>
      )}
      <button className="btn primary ev-big" disabled={!chosen || !me} onClick={() => setRound('new')}>Log round {mine.length + 1}</button>
      {mine.length > 0 && <button className="btn ev-big" onClick={() => setFinishing(true)}>I'm done</button>}
      {!me && <div className="small muted">Sign in to log rounds.</div>}
      {round && chosen && (
        <RoundSheet key={round === 'new' ? 'new' : round.id} n={round === 'new' ? mine.length + 1 : mine.indexOf(round) + 1} match={round === 'new' ? undefined : round}
          format={e.format} decks={decks.data ?? []} oppName={round === 'new' ? '' : oppName(round)}
          onClose={() => setRound(null)}
          onSave={async (body) => {
            if (round === 'new') {
              const sessionId = await ensureSession();
              await api('/matches', { method: 'POST', body: { ...body, sessionId, aVersionId: chosen.id, aPlayer: me, venue: e.kind === 'arena' ? 'Arena' : e.kind === 'mtgo' ? 'MTGO' : 'Paper', complete: true } });
            } else await api(`/matches/${round.id}`, { method: 'PATCH', body });
            setRound(null); matches.reload(); decks.reload(); toast('Saved');
          }}
          onDelete={round === 'new' ? undefined : async () => { await api(`/matches/${round.id}`, { method: 'DELETE' }); setRound(null); matches.reload(); }} />
      )}
      {finishing && <Finish eventId={id} record={recordText} deckId={chosen?.deckId} current={e.results?.find((r) => r.player === me)?.finish ?? ''} onClose={() => setFinishing(false)} onDone={() => { setFinishing(false); go('events', id); }} />}
    </div>
  );
}

type Win = 'a' | 'b' | 'draw';
interface GameDraft { winner?: Win; aOnPlay: boolean }

/** Who is on the play next: the loser of the last game chooses, and players almost always play first. */
const nextOnPlay = (prev: GameDraft) => (prev.winner === 'b' ? true : prev.winner === 'a' ? false : !prev.aOnPlay);
/** Best of three: over at two wins or three games. */
const decided = (gs: GameDraft[]) => gs.filter((g) => g.winner === 'a').length >= 2 || gs.filter((g) => g.winner === 'b').length >= 2 || gs.length >= 3;

function RoundSheet({ n, match, format, decks, oppName, onClose, onSave, onDelete }: {
  n: number; match?: Match; format: string; decks: DeckSummary[]; oppName: string;
  onClose: () => void; onSave: (b: Record<string, unknown>) => Promise<void>; onDelete?: () => Promise<void>;
}) {
  const [opp, setOpp] = useState(oppName);
  const [query, setQuery] = useState('');
  const [searching, setSearching] = useState(false);
  const [games, setGames] = useState<GameDraft[]>(match?.games.map((g) => ({ winner: g.winner, aOnPlay: g.aOnPlay })) ?? [{ aOnPlay: true }]);
  const [notes, setNotes] = useState(match?.notes ?? '');
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);

  // The format's decks, most played first. Typing filters them; a name that matches none can still be used.
  const named = decks.filter((d) => d.format === format && !d.archived).sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0) || a.name.localeCompare(b.name));
  const q = query.trim().toLowerCase();
  const shown = q ? named.filter((d) => d.name.toLowerCase().includes(q)).slice(0, 8) : named.slice(0, 6);
  const exact = named.some((d) => d.name.toLowerCase() === q);
  if (opp && !shown.some((d) => d.name === opp) && !q) shown.unshift({ id: '_', name: opp } as DeckSummary);

  const setGame = (i: number, p: Partial<GameDraft>) => setGames((gs) => {
    const next = gs.map((g, j) => (j === i ? { ...g, ...p } : g));
    // Keep the play/draw guess for later games in step, and add or drop the next game as the match goes.
    for (let j = i + 1; j < next.length; j++) next[j] = { ...next[j], aOnPlay: nextOnPlay(next[j - 1]) };
    const out: GameDraft[] = [];
    for (const g of next) { out.push(g); if (!g.winner || decided(out)) break; }
    if (out.at(-1)!.winner && !decided(out)) out.push({ aOnPlay: nextOnPlay(out.at(-1)!) });
    return out;
  });
  const played = games.filter((g) => g.winner);
  const w = played.filter((g) => g.winner === 'a').length, l = played.filter((g) => g.winner === 'b').length;
  const label = !played.length ? 'Save' : `Save · ${w > l ? 'won' : l > w ? 'lost' : 'drew'} ${w}–${l}`;
  const save = async () => {
    setErr('');
    if (!opp.trim()) { setErr('Name their deck.'); return; }
    if (!played.length) { setErr('Tap who won game 1.'); return; }
    setBusy(true);
    try { await onSave({ bDeck: opp.trim(), games: played, notes: notes.trim() }); } catch (x: any) { setErr(x.message); setBusy(false); }
  };

  return (
    <Modal title={`Round ${n}`} onClose={onClose} sheet>
      <div className="field">Their deck
        <div className="ev-chips">
          {shown.map((d) => <button key={d.id} type="button" className={`ev-chip ${opp === d.name ? 'on' : ''}`} aria-pressed={opp === d.name} onClick={() => { setOpp(d.name); setQuery(''); setSearching(false); }}>{d.name}</button>)}
          {q && !exact && <button type="button" className={`ev-chip ${opp === query.trim() ? 'on' : ''}`} onClick={() => { setOpp(query.trim()); setQuery(''); setSearching(false); }}>Use “{query.trim()}”</button>}
          {!searching && <button type="button" className="ev-chip" onClick={() => setSearching(true)}>Search or type…</button>}
        </div>
        {searching && <input className="input" value={query} onChange={(x) => setQuery(x.target.value)} placeholder="Deck name" autoFocus
          onKeyDown={(x) => { if (x.key === 'Enter' && query.trim()) { const hit = named.find((d) => d.name.toLowerCase() === q) ?? (shown.length === 1 ? shown[0] : undefined); setOpp(hit?.name ?? query.trim()); setQuery(''); setSearching(false); } }} />}
      </div>
      <div className="field">Games
        {games.map((g, i) => (
          <div key={i} className="ev-game">
            <button type="button" className="ev-pd" onClick={() => setGame(i, { aOnPlay: !g.aOnPlay })} title="Tap to switch">
              <b>G{i + 1}</b><span className="small muted">{g.aOnPlay ? 'on the play' : 'on the draw'}</span>
            </button>
            {(['a', 'b', 'draw'] as const).map((r) => (
              <button key={r} type="button" aria-pressed={g.winner === r} className={`ev-seg ${g.winner === r ? (r === 'a' ? 'won' : r === 'b' ? 'lost' : 'drew') : ''}`}
                onClick={() => setGame(i, { winner: g.winner === r ? undefined : r })}>{r === 'a' ? 'Won' : r === 'b' ? 'Lost' : 'Draw'}</button>
            ))}
          </div>
        ))}
      </div>
      <label className="field">Note <span className="muted">(optional)</span><input className="input" value={notes} onChange={(x) => setNotes(x.target.value)} /></label>
      {err && <div className="bad">{err}</div>}
      <button className="btn primary ev-big" disabled={busy} onClick={save}>{label}</button>
      {onDelete && <button className="link small bad" style={{ alignSelf: 'center' }} onClick={() => { if (window.confirm(`Delete round ${n}?`)) onDelete(); }}>Delete round</button>}
    </Modal>
  );
}

function Finish({ eventId, record, deckId, current, onClose, onDone }: { eventId: string; record: string; deckId?: string; current: string; onClose: () => void; onDone: () => void }) {
  const [finish, setFinish] = useState(current);
  const [err, setErr] = useState('');
  const save = async () => {
    try { await api(`/events/${eventId}/result`, { method: 'PUT', body: { finish: finish.trim(), record, deckId } }); onDone(); } catch (x: any) { setErr(x.message); }
  };
  return (
    <Modal title="How it ended" onClose={onClose} sheet>
      <div className="ev-chips">{['Dropped', 'Missed Top 8', 'Top 8', 'Won'].map((f) => <button key={f} type="button" className={`ev-chip ${finish === f ? 'on' : ''}`} onClick={() => setFinish(f)}>{f}</button>)}</div>
      <input className="input" value={finish} onChange={(x) => setFinish(x.target.value)} placeholder="Or say it: Day 2, 14th of 60…" />
      <div className="small muted">Saves {record} and this finish to the event's results.</div>
      {err && <div className="bad">{err}</div>}
      <button className="btn primary ev-big" onClick={save}>Save</button>
    </Modal>
  );
}
