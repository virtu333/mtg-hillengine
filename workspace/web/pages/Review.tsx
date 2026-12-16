import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { api } from '../api.ts';
import { useCardPreview, imageUrl } from '../decklist.tsx';
import { fmtDate, go, Modal, useApi, useToast } from '../ui.tsx';
import { AskedHands, AskedHandView } from '../hands.tsx';
import type { CardInfo, Question } from '../types.ts';
import {
  CONFIDENCE, DEFAULT_QUESTION, OTHER_PLAY, OUTCOMES, kindLabel, phaseLabel, playLabel,
  type Agreement, type Answer, type Confidence, type HistoryLine, type IndexEntry, type Outcome, type PermanentView, type ReviewChoices, type ReviewPrompt, type ReviewReveal, type SideView, type SpreadRow, type StackView,
} from '../../shared/review.ts';

interface Summary { id: string; title: string; question: string; createdAt: string; picked: boolean; forMe: boolean; answered: boolean; answerCount: number; resolved?: Outcome }
interface Detail extends Summary {
  prompt: ReviewPrompt;
  cards: Record<string, CardInfo>;
  assignedTo: { id: string; name: string }[];
  mine?: { first?: Answer; revisions: Answer[] };
  canAnswer: boolean;
  canResolve: boolean;
  reveal?: Partial<ReviewReveal> & { played: HistoryLine[] };
  answers?: { player: string; first: Answer; latest?: Answer }[];
  resolution?: { outcome: Outcome; note: string; owner?: string; questionId?: string; by?: string; at: string };
  source?: { matchId?: string; sessionId?: string; seat: number; player?: string; picked?: string[] };
  spread?: SpreadRow[];
  agreement?: Agreement;
  splitQuestionId?: string;
}

export function ReviewPage({ id, sub }: { id?: string; sub?: string }) {
  // #/review/new/<recordId> opens that game's decisions (from a table report).
  if (id === 'new') return <Picker key={sub} initial={sub} />;
  if (id === 'hand' && sub) return <AskedHandView key={sub} id={sub} />;
  if (id) return <ReviewView id={id} />;
  return <ReviewList />;
}

// ---------- list ----------

function ReviewList() {
  const { data } = useApi<Summary[]>('/reviews');
  const open = data?.filter((r) => r.forMe && !r.answered && !r.picked) ?? [];
  const rest = data?.filter((r) => !open.includes(r)) ?? [];
  const row = (r: Summary) => (
    <tr key={r.id} className="click" onClick={() => go('review', r.id)}>
      <td>{r.title}</td>
      <td className="muted">{r.resolved ? OUTCOMES[r.resolved] : r.answerCount ? `${r.answerCount} answered` : ''}</td>
      <td className="muted" style={{ width: 110 }}>{fmtDate(r.createdAt)}</td>
    </tr>
  );
  return (
    <>
      <div className="bar"><h1>Review</h1><div className="grow" /><button className="btn primary" onClick={() => go('review', 'new')}>Pick a decision</button></div>
      {data && !data.length && <div className="card empty">Pick a decision from a recorded game. A teammate sees only that player's side, says what they'd do, then sees what was played.</div>}
      {open.length > 0 && <Table title="To answer">{open.map(row)}</Table>}
      {rest.length > 0 && <Table title={open.length ? 'Done' : undefined}>{rest.map(row)}</Table>}
      <AskedHands />
    </>
  );
}

const Table = ({ title, children }: { title?: string; children: ReactNode }) => (
  <div className="col" style={{ maxWidth: 900 }}>
    {title && <h2>{title}</h2>}
    <div className="card" style={{ padding: '8px 20px' }}><table className="t"><tbody>{children}</tbody></table></div>
  </div>
);

// ---------- picking ----------

function Picker({ initial }: { initial?: string }) {
  const { data: logs, error } = useApi<{ recordId: string; receivedAt: string; players: string[]; games: number }[]>('/review/logs');
  const [recordId, setRecordId] = useState<string | undefined>(initial);
  if (recordId) return <DecisionPicker recordId={recordId} onBack={() => (initial ? go('review', 'new') : setRecordId(undefined))} />;
  return (
    <>
      <div className="bar"><a href="#/review">Review</a><span className="muted">/</span><h1>Pick a decision</h1></div>
      {error && <div className="bad">{error}</div>}
      {logs && !logs.length && <div className="card empty">No recorded games yet. Games between two people on the team server are recorded.</div>}
      {!!logs?.length && (
        <Table>
          {logs.map((l) => (
            <tr key={l.recordId} className="click" onClick={() => setRecordId(l.recordId)}>
              <td>{l.players.join(' vs ')}</td>
              <td className="muted">{l.games ? `${l.games} games` : ''}</td>
              <td className="muted" style={{ width: 110 }}>{fmtDate(l.receivedAt)}</td>
            </tr>
          ))}
        </Table>
      )}
    </>
  );
}

function DecisionPicker({ recordId, onBack }: { recordId: string; onBack: () => void }) {
  const { data, error } = useApi<{ players: string[]; decisions: IndexEntry[] }>(`/review/logs/${encodeURIComponent(recordId)}`);
  const [seat, setSeat] = useState<number | null>(null);
  const [game, setGame] = useState(1);
  const [pick, setPick] = useState<IndexEntry>();
  const [passes, setPasses] = useState(false);
  const games = useMemo(() => [...new Set(data?.decisions.map((d) => d.game))], [data]);
  const isPass = (d: IndexEntry) => d.label === 'Pass' || (d.prompt === 'Priority' && /^Turn \d+ — P\d$/.test(d.label));
  const shown = data?.decisions.filter((d) => d.game === game && (seat === null || d.actor === seat) && (passes || !isPass(d))) ?? [];
  // The engine's labels say P1 and P2; seat 1 is side A of the match.
  const named = (label: string) => label.replace(/\bP([12])\b/g, (_, n: string) => data?.players[Number(n) - 1] ?? `P${n}`);
  return (
    <>
      <div className="bar"><button className="link" onClick={onBack}>Pick a decision</button><span className="muted">/</span><h1>{data?.players.join(' vs ') ?? ''}</h1></div>
      {error && <div className="bad">{error}</div>}
      {data && (
        <div className="bar">
          {games.map((g) => <button key={g} className={`btn small ${g === game ? 'seg-on' : ''}`} onClick={() => setGame(g)}>Game {g}</button>)}
          <div className="grow" />
          <button className={`btn small ${passes ? 'seg-on' : ''}`} onClick={() => setPasses(!passes)}>Passes</button>
          {[null, 0, 1].map((s) => <button key={String(s)} className={`btn small ${s === seat ? 'seg-on' : ''}`} onClick={() => setSeat(s)}>{s === null ? 'Both' : data.players[s]}</button>)}
        </div>
      )}
      {!!shown.length && (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 900 }}>
          <table className="t small">
            <tbody>
              {shown.map((d) => {
                const usable = d.verified && !d.taken_back;
                return (
                  <tr key={d.ordinal} className={usable ? 'click' : ''} style={usable ? undefined : { color: 'var(--muted)' }} onClick={() => usable && setPick(d)}>
                    <td style={{ width: 48 }}>T{d.turn}</td>
                    <td style={{ width: 150 }}>{phaseLabel(d.phase)}</td>
                    <td style={{ width: 90 }}>{data!.players[d.actor]}</td>
                    <td>{d.prompt && d.prompt !== 'Priority' ? <span className="muted">{kindLabel(d.prompt)}: </span> : null}{named(d.label)}{!d.verified ? ' (can’t replay)' : d.taken_back ? ' (taken back)' : ''}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {pick && data && <CreateReview recordId={recordId} entry={{ ...pick, label: named(pick.label) }} actor={data.players[pick.actor]} onClose={() => setPick(undefined)} />}
    </>
  );
}

function CreateReview({ recordId, entry, actor, onClose }: { recordId: string; entry: IndexEntry; actor: string; onClose: () => void }) {
  const { data: players } = useApi<{ id: string; name: string; profile?: boolean }[]>('/players');
  const [question, setQuestion] = useState(DEFAULT_QUESTION);
  const [who, setWho] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const create = async () => {
    setBusy(true); setErr('');
    try {
      const r = await api<{ id: string }>('/reviews', { body: { recordId, ordinal: entry.ordinal, line: entry.line, question, assignedTo: who } });
      go('review', r.id);
    } catch (e: any) { setErr(e.message); setBusy(false); }
  };
  return (
    <Modal title={`Game ${entry.game} · Turn ${entry.turn} · ${phaseLabel(entry.phase)} · ${actor}`} onClose={onClose}>
      <div className="small muted">The reviewer sees {actor}’s side just before this: {entry.label}</div>
      <label className="field">Question<input className="input" value={question} onChange={(e) => setQuestion(e.target.value)} /></label>
      <div className="field">Ask
        <div className="bar" style={{ gap: 8 }}>
          {players?.filter((p) => p.profile).map((p) => (
            <label key={p.id} className="bar small" style={{ gap: 4 }}>
              <input type="checkbox" checked={who.includes(p.id)} onChange={(e) => setWho((w) => (e.target.checked ? [...w, p.id] : w.filter((x) => x !== p.id)))} />{p.name}
            </label>
          ))}
          {!who.length && <span className="small muted">Anyone</span>}
        </div>
      </div>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={busy} onClick={create}>{busy ? 'Replaying…' : 'Create'}</button></div>
    </Modal>
  );
}

// ---------- one review ----------

function ReviewView({ id }: { id: string }) {
  const { data: r, error, setData } = useApi<Detail>(`/reviews/${id}`);
  const toast = useToast();
  const post = async (path: string, body?: unknown) => {
    try { setData(await api<Detail>(`/reviews/${id}/${path}`, { body: body ?? {} })); } catch (e: any) { toast(e.message); }
  };
  if (error) return <div className="bad">{error}</div>;
  if (!r) return null;
  const seen = !!r.reveal;
  return (
    <>
      <div className="bar"><a href="#/review">Review</a><span className="muted">/</span><h1>{r.title}</h1></div>
      <div className="row" style={{ alignItems: 'stretch' }}>
        <div className="col" style={{ flex: '3 1 560px', minWidth: 0 }}>
          <Board prompt={r.prompt} cards={r.cards} />
        </div>
        <div className="col" style={{ flex: '1 1 280px', minWidth: 0 }}>
          <History lines={r.prompt.history} partial={r.prompt.history_partial} />
        </div>
      </div>
      <div className="row">
        <div className="card col" style={{ flex: '1 1 420px', maxWidth: 640 }}>
          <h2>{r.question}</h2>
          {r.canAnswer && (!r.mine || seen) && <AnswerForm key={r.mine?.revisions.length ?? -1} prompt={r.prompt} mine={r.mine} onSubmit={(a) => post('answer', a)} onSkip={r.mine ? undefined : () => post('skip')} />}
          {!r.canAnswer && !seen && <div className="muted">Sign in with your own profile to answer.</div>}
          {r.reveal && <Reveal r={r} onRest={() => post('rest')} />}
        </div>
        {seen && (
          <div className="col" style={{ flex: '1 1 320px', maxWidth: 520 }}>
            {!!r.spread?.length && <Spread rows={r.spread} agreement={r.agreement} splitQuestionId={r.splitQuestionId} />}
            {!!r.answers?.length && (
              <div className="card col">
                <h2>Answers</h2>
                {r.answers.map((a) => (
                  <div key={a.player} className="col" style={{ gap: 2 }}>
                    <div><b>{a.player}</b> <span className="muted small">{a.first.confidence}</span></div>
                    {a.first.play && <div>{playLabel(r.prompt, a.first.play)}</div>}
                    {a.first.line && <div className={a.first.play ? 'small' : undefined}>{a.first.line}</div>}
                    {a.first.why && <div className="muted small">{a.first.why}</div>}
                    {a.latest && <div className="small">Later: {a.latest.play ? playLabel(r.prompt, a.latest.play) : a.latest.line}</div>}
                  </div>
                ))}
              </div>
            )}
            {(r.canResolve || r.resolution) && <Resolve r={r} onSave={(b) => post('resolve', b)} />}
            {r.source?.picked && <div className="small muted">Picked for: {r.source.picked.join(', ')}</div>}
            {r.source?.sessionId && <a className="small" href={`#/sessions/${r.source.sessionId}`}>Match</a>}
          </div>
        )}
      </div>
    </>
  );
}

type Draft = { line: string; why: string; confidence: Confidence; play?: string };

function AnswerForm({ prompt, mine, onSubmit, onSkip }: { prompt: ReviewPrompt; mine?: Detail['mine']; onSubmit: (a: Draft) => void; onSkip?: () => void }) {
  const last = mine?.revisions.at(-1) ?? mine?.first;
  const choices = prompt.choices;
  const [editing, setEditing] = useState(!mine);
  const [play, setPlay] = useState<string | undefined>(last?.play);
  const [line, setLine] = useState(last?.line ?? '');
  const [why, setWhy] = useState(last?.why ?? '');
  const [confidence, setConfidence] = useState<Confidence | undefined>(last?.confidence);
  if (!editing) {
    return (
      <div className="col" style={{ gap: 4 }}>
        <div className="small muted">{mine?.first ? `You said (${mine.first.confidence})` : 'You didn’t answer'}</div>
        {mine?.first?.play && <div>{playLabel(prompt, mine.first.play)}</div>}
        {mine?.first?.line && <div className={mine.first.play ? 'small' : undefined}>{mine.first.line}</div>}
        {mine?.first?.why && <div className="muted small">{mine.first.why}</div>}
        {mine && mine.revisions.length > 0 && <div className="small">Changed to: {mine.revisions.at(-1)!.play ? playLabel(prompt, mine.revisions.at(-1)!.play!) : mine.revisions.at(-1)!.line}</div>}
        <div><button className="link small" onClick={() => setEditing(true)}>Change my answer</button></div>
      </div>
    );
  }
  return (
    <div className="col">
      {choices && <PlayPicker prompt={prompt} choices={choices} value={play} onChange={setPlay} />}
      <label className="field">{choices ? 'Plan (optional)' : 'Your play'}<input className="input" value={line} onChange={(e) => setLine(e.target.value)} autoFocus={!choices} /></label>
      <label className="field">Why<textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={3} value={why} onChange={(e) => setWhy(e.target.value)} /></label>
      <div className="bar" style={{ gap: 6 }}>
        <span className="small muted">Confidence</span>
        {CONFIDENCE.map((c) => <button key={c} className={`btn small ${confidence === c ? 'seg-on' : ''}`} onClick={() => setConfidence(c)}>{c[0].toUpperCase() + c.slice(1)}</button>)}
        <div className="grow" />
        {onSkip && <button className="link small" onClick={onSkip}>Show without answering</button>}
        {mine && <button className="link small" onClick={() => setEditing(false)}>Cancel</button>}
        <button className="btn primary" disabled={(choices ? !play : !line.trim()) || !confidence} onClick={() => { onSubmit({ line, why, confidence: confidence!, ...(choices ? { play } : {}) }); setEditing(false); }}>{mine ? 'Save' : 'Commit'}</button>
      </div>
    </div>
  );
}

/** Pick one play: a listed one, attackers, blocks, or something else. */
function PlayPicker({ prompt, choices, value, onChange }: { prompt: ReviewPrompt; choices: ReviewChoices; value?: string; onChange: (key: string) => void }) {
  const names = new Map<string, string>();
  for (const side of [prompt.board.you, prompt.board.opponent]) for (const p of side.battlefield) if (p.name) names.set(p.r, p.name);
  const name = (r: string) => names.get(r) ?? 'A creature';
  const other = value === OTHER_PLAY;
  const otherButton = <button className={`btn small ${other ? 'seg-on' : ''}`} onClick={() => onChange(OTHER_PLAY)}>Something else</button>;
  if (choices.kind === 'plays') {
    return (
      <div className="field">Your play
        <div className="bar" style={{ gap: 6, flexWrap: 'wrap' }}>
          {choices.plays.map((p) => <button key={p.key} className={`btn small ${value === p.key ? 'seg-on' : ''}`} onClick={() => onChange(p.key)}>{p.label}</button>)}
          {otherButton}
        </div>
      </div>
    );
  }
  const parts = value && !other ? value.slice(value.indexOf(':') + 1).split(',').filter(Boolean) : [];
  if (choices.kind === 'attack') {
    const set = (r: string, on: boolean) => {
      const next = choices.attackers.filter((a) => (a === r ? on : parts.includes(a)));
      onChange(`attack:${next.join(',')}`);
    };
    return (
      <div className="field">Attack with
        <div className="bar" style={{ gap: 10, flexWrap: 'wrap' }}>
          {choices.attackers.map((r) => <label key={r} className="bar small" style={{ gap: 4 }}><input type="checkbox" checked={parts.includes(r)} onChange={(e) => set(r, e.target.checked)} />{name(r)}</label>)}
          {!value && <button className="btn small" onClick={() => onChange('attack:')}>No attack</button>}
          {value && !other && <span className="small muted">{playLabel(prompt, value)}</span>}
          {otherButton}
        </div>
      </div>
    );
  }
  const blocked = (b: string) => parts.find((x) => x.startsWith(`${b}>`))?.split('>')[1] ?? '';
  const set = (b: string, attacker: string) => {
    const next = choices.blockers.flatMap((o) => { const a = o.r === b ? attacker : blocked(o.r); return a ? [`${o.r}>${a}`] : []; });
    onChange(`block:${next.join(',')}`);
  };
  return (
    <div className="field">Blocks
      <div className="col" style={{ gap: 4 }}>
        {choices.blockers.map((o) => (
          <label key={o.r} className="bar small" style={{ gap: 6 }}>
            <span style={{ minWidth: 140 }}>{name(o.r)}</span>
            <select className="select" value={blocked(o.r)} onChange={(e) => set(o.r, e.target.value)} aria-label={`${name(o.r)} blocks`}>
              <option value="">No block</option>
              {o.attackers.map((a) => <option key={a} value={a}>{name(a)}</option>)}
            </select>
          </label>
        ))}
        <div className="bar" style={{ gap: 6 }}>
          {!value && <button className="btn small" onClick={() => onChange('block:')}>No blocks</button>}
          {otherButton}
        </div>
      </div>
    </div>
  );
}

/** How blind answers split, with the play that was made marked. */
function Spread({ rows, agreement, splitQuestionId }: { rows: SpreadRow[]; agreement?: Agreement; splitQuestionId?: string }) {
  const total = rows.reduce((n, r) => n + r.count, 0);
  return (
    <div className="card col" style={{ gap: 4 }}>
      <h2>Picks</h2>
      {rows.map((r) => (
        <div key={r.key} className="bar" style={{ gap: 8 }}>
          <span style={{ minWidth: 24 }}>{r.count}</span>
          <span className="grow">{r.label}{r.played && <span className="muted small"> · played</span>}</span>
          <span className="muted small">{r.players.join(', ')}</span>
        </div>
      ))}
      {agreement === 'agreed' && <div className="small muted">{total} blind answers, most agree.</div>}
      {agreement === 'split' && <div className="small muted">{total} blind answers, split.{splitQuestionId && <> <a href="#/questions">In Questions</a></>}</div>}
    </div>
  );
}

function Reveal({ r, onRest }: { r: Detail; onRest: () => void }) {
  const rv = r.reveal!;
  const shownRest = rv.continuation !== undefined;
  return (
    <div className="col" style={{ gap: 8, borderTop: '1px solid var(--line)', paddingTop: 12 }}>
      <div className="small muted">Played</div>
      {rv.played.length ? rv.played.map((l, i) => <div key={i}>{l.text}</div>) : <div className="muted">Nothing logged</div>}
      {!shownRest && <div><button className="btn small" onClick={onRest}>What happened next</button></div>}
      {shownRest && (
        <>
          {!!rv.continuation?.length && <div className="small muted" style={{ marginTop: 6 }}>Then</div>}
          {rv.continuation?.map((l, i) => <div key={i} className="small">{l.text}</div>)}
          <div className="small" style={{ marginTop: 6 }}>
            {rv.game_result ? `${rv.game_result === 'draw' ? 'Game drawn' : `This player ${rv.game_result} game ${r.prompt.board.game}`}` : 'No result recorded'}
            {rv.match_result ? `, ${rv.match_result} the match` : ''}
          </div>
        </>
      )}
    </div>
  );
}

function Resolve({ r, onSave }: { r: Detail; onSave: (b: unknown) => void }) {
  const { data: questions } = useApi<Question[]>(r.canResolve ? '/questions' : null);
  const { data: players } = useApi<{ id: string; name: string; profile?: boolean }[]>(r.canResolve ? '/players' : null);
  const [outcome, setOutcome] = useState<Outcome | undefined>(r.resolution?.outcome);
  const [note, setNote] = useState(r.resolution?.note ?? '');
  const [owner, setOwner] = useState(r.resolution?.owner ?? '');
  const [questionId, setQuestionId] = useState(r.resolution?.questionId ?? '');
  if (!r.canResolve) {
    const res = r.resolution!;
    return <div className="card col" style={{ gap: 4 }}><h2>{OUTCOMES[res.outcome]}</h2>{res.note && <div>{res.note}</div>}{res.owner && <div className="small muted">{res.owner}</div>}</div>;
  }
  return (
    <div className="card col">
      <div className="bar" style={{ gap: 6 }}>
        {(Object.keys(OUTCOMES) as Outcome[]).map((o) => <button key={o} className={`btn small ${outcome === o ? 'seg-on' : ''}`} onClick={() => setOutcome(o)}>{OUTCOMES[o]}</button>)}
      </div>
      <input className="input" placeholder="Note" aria-label="Note" value={note} onChange={(e) => setNote(e.target.value)} />
      <div className="bar">
        <select className="select grow" aria-label="Owner" value={owner} onChange={(e) => setOwner(e.target.value)}>
          <option value="">Owner</option>
          {players?.filter((p) => p.profile).map((p) => <option key={p.id} value={p.name}>{p.name}</option>)}
        </select>
        <select className="select grow" aria-label="Question" value={questionId} onChange={(e) => setQuestionId(e.target.value)}>
          <option value="">Question</option>
          {questions?.filter((q) => q.status === 'open' || q.status === 'testing' || q.id === questionId).map((q) => <option key={q.id} value={q.id}>{q.title}</option>)}
        </select>
      </div>
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={!outcome} onClick={() => onSave({ outcome, note, owner, questionId })}>Save</button></div>
    </div>
  );
}

function History({ lines, partial }: { lines: HistoryLine[]; partial?: boolean }) {
  // Newest at the bottom, scrolled into view.
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => { const el = end.current?.parentElement; if (el) el.scrollTop = el.scrollHeight; }, [lines]);
  return (
    <div className="card col rv-history" style={{ gap: 2, padding: 16 }}>
      {partial && <div className="small muted">Part of this game couldn’t be replayed.</div>}
      {!lines.length && <div className="small muted">No earlier actions this game.</div>}
      {lines.map((l, i) => (/^Turn \d+/.test(l.text)
        ? <div key={i} className="small muted" style={{ marginTop: i ? 8 : 0 }}>{l.text}</div>
        : <div key={i} className="small">{l.text}</div>))}
      <div ref={end} />
    </div>
  );
}

// ---------- the board ----------

function Board({ prompt, cards }: { prompt: ReviewPrompt; cards: Record<string, CardInfo> }) {
  const b = prompt.board;
  const { handlers, node } = useCardPreview(cards);
  const names = useMemo(() => {
    const m = new Map<string, string>();
    for (const s of [b.you, b.opponent]) for (const z of [s.hand, s.graveyard, s.exile, s.battlefield]) for (const x of z) if (x.name) m.set(x.r, x.name);
    for (const s of b.stack) if (s.name) m.set(s.r, s.name);
    return m;
  }, [b]);
  const ref = (r: string) => (r === 'you' ? 'you' : r === 'opponent' ? 'opponent' : names.get(r) ?? 'a card');
  const card = (name: string | undefined, key: string, extra: ReactNode = null, cls = '') => {
    const src = name ? imageUrl(cards[name]) : undefined;
    return (
      <div key={key} className={`rv-card ${cls}`} {...(name ? handlers(name) : {})} aria-label={name ?? 'Card'}>
        {src ? <img src={src} alt={name} loading="lazy" /> : <div className="rv-noimg">{name ?? ''}</div>}
        {extra}
      </div>
    );
  };
  const perm = (p: PermanentView) => {
    const badges: string[] = [];
    if (p.power !== undefined) badges.push(`${p.power}/${p.toughness}`);
    if (p.loyalty !== undefined) badges.push(`${p.loyalty}`);
    for (const [k, n] of Object.entries(p.counters ?? {})) if (k !== 'Loyalty') badges.push(`${n} ${k.replace('Plus1Plus1', '+1/+1').replace('Minus1Minus1', '-1/-1').toLowerCase()}`);
    const notes: string[] = [];
    if (p.damage) notes.push(`${p.damage} dmg`);
    if (p.sick) notes.push('new');
    if (p.attached_to) notes.push(`on ${ref(p.attached_to)}`);
    if (p.blocking?.length) notes.push(`blocks ${p.blocking.map(ref).join(', ')}`);
    return card(p.name, p.r, (
      <>
        {badges.length > 0 && <span className="rv-pt">{badges.join(' · ')}</span>}
        {notes.length > 0 && <span className="rv-note">{notes.join(' · ')}</span>}
      </>
    ), `${p.tapped ? 'tapped' : ''} ${p.attacking ? 'attacking' : ''}`);
  };
  const field = (s: SideView) => {
    const lands = s.battlefield.filter((p) => p.types.includes('land') && !p.types.includes('creature'));
    const other = s.battlefield.filter((p) => !lands.includes(p));
    return (
      <>
        <div className="rv-row">{other.map(perm)}</div>
        <div className="rv-row">{lands.map(perm)}</div>
      </>
    );
  };
  const zones = (s: SideView) => (
    <>
      <span>Library {s.library}</span>
      {s.graveyard.length > 0 && <Zone label="Graveyard" items={s.graveyard} handlers={handlers} />}
      {s.exile.length > 0 && <Zone label="Exile" items={s.exile} handlers={handlers} />}
      {s.poison ? <span>Poison {s.poison}</span> : null}
    </>
  );
  const stackItem = (s: StackView) => (
    <div key={s.r} className="rv-stack-item">
      {card(s.name, s.r)}
      <div className="small">{s.yours ? 'Yours' : 'Opponent’s'} {s.kind}{s.targets?.length ? `, targeting ${s.targets.map(ref).join(', ')}` : ''}</div>
    </div>
  );
  const mana = Object.entries(b.you.mana ?? {}).map(([k, n]) => `${n}${k}`).join(' ');
  return (
    <div className="rv-board">
      <div className="rv-strip"><b>Opponent</b><span className="rv-life">{b.opponent.life}</span><span>Hand {b.opponent.hand_count}</span>{zones(b.opponent)}</div>
      {b.opponent.hand.length > 0 && <div className="rv-row rv-known">{b.opponent.hand.map((c) => card(c.name, c.r))}<span className="small">Known in hand</span></div>}
      <div className="rv-side">{field(b.opponent)}</div>
      <div className="rv-mid">
        <span>Turn {b.turn} · {b.your_turn ? 'Your turn' : 'Opponent’s turn'} · {phaseLabel(b.phase)}</span>
        {b.decision && b.decision !== 'Priority' && <b>{kindLabel(b.decision)}</b>}
        {mana && <span>Floating {mana}</span>}
      </div>
      {b.stack.length > 0 && <div className="rv-row rv-stack">{b.stack.map(stackItem)}</div>}
      <div className="rv-side">{field(b.you)}</div>
      <div className="rv-strip"><b>You</b><span className="rv-life">{b.you.life}</span>{zones(b.you)}</div>
      <div className="rv-row rv-hand">{b.you.hand.map((c) => card(c.name, c.r))}</div>
      {node}
    </div>
  );
}

function Zone({ label, items, handlers }: { label: string; items: { r: string; name?: string }[]; handlers: (name: string) => object }) {
  const [open, setOpen] = useState(false);
  return (
    <span className="rv-zone">
      <button className="link" onClick={() => setOpen(!open)}>{label} {items.length}</button>
      {open && <span className="rv-zone-list">{items.map((c) => <span key={c.r} {...(c.name ? handlers(c.name) : {})}>{c.name ?? 'Face-down card'}</span>)}</span>}
    </span>
  );
}
