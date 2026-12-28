import { useState } from 'react';
import { api } from '../api.ts';
import { Explainer, fmtDate, Modal, Term, useApi, useToast } from '../ui.tsx';
import { usePlay } from '../play.tsx';
import type { Question } from '../types.ts';
import { questionFormat } from '../../shared/model.ts';
import { formatName, useFormat } from '../format.tsx';
import type { TourEvent } from '../../shared/events.ts';
import { useMe } from '../auth.tsx';

type Q = Question & { score: number; matchCount?: number };
const STATUS: Record<Question['status'], string> = { open: 'Open', testing: 'Testing', answered: 'Answered', dropped: 'Dropped' };
const COST: [number, string][] = [[1, 'Low'], [3, 'Medium'], [10, 'High']];

export function QuestionsPage() {
  const { format } = useFormat();
  const { data: all, reload } = useApi<Q[]>('/questions');
  const data = all?.filter((q) => questionFormat(q) === format);
  const [edit, setEdit] = useState<Q | 'new' | null>(null);
  const play = usePlay();
  const game = useApi<{ game?: string | null }>('/meta').data?.game;
  const events = useApi<TourEvent[]>('/events');
  const byId = new Map((events.data ?? []).map((e) => [e.id, e]));
  // "St. Louis · lists Jan 15": the date the answer is needed by.
  const neededFor = (id?: string) => {
    const e = id ? byId.get(id) : undefined;
    return e ? <a className="ev-need" href={`#/events/${e.id}`} onClick={(x) => x.stopPropagation()}>{e.name.replace(/^SCG CON\s+/i, '')} · {e.listsDue ? `lists ${fmtDate(e.listsDue)}` : fmtDate(e.start)}</a> : null;
  };
  return (
    <>
      <div className="bar"><h1>Questions</h1><div className="grow" /><button className="btn primary" onClick={() => setEdit('new')}>Ask a question</button></div>
      {data && !data.length && (
        <Explainer title="What the team is trying to find out.">
          Each question names the decision it feeds, like "Duress or Spell Snare in the main for St. Louis?". The ones most likely to change a decision, for the fewest hours of testing, go first. When you press Play you can say a match counts toward one.
        </Explainer>
      )}
      {!!data?.length && (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 960 }}>
          <table className="t stack">
            <thead><tr><th>Question</th><th style={{ width: '18%' }}>Needed for</th><th style={{ width: '11%' }}>Owner</th><th style={{ width: '12%' }}>Matches</th><th style={{ width: '10%' }}><Term tip="Chance it changes the decision, times the cost of getting it wrong, divided by hours. Highest first.">Priority</Term></th><th style={{ width: '12%' }}>Status</th><th style={{ width: 70 }} /></tr></thead>
            <tbody>
              {data.map((q) => {
                const done = q.status === 'answered' || q.status === 'dropped';
                return (
                  <tr key={q.id} className="click" onClick={() => setEdit(q)} style={done ? { color: 'var(--muted)' } : undefined}>
                    <td>
                      <div style={{ fontWeight: done ? 400 : 500 }}>{q.title}</div>
                      {done ? q.answer && <div className="small">{q.answer}</div> : q.decision && <div className="small muted">Decides: {q.decision}</div>}
                      {q.captainRank !== undefined && !done && <div className="small muted">Moved up: {q.captainReason}</div>}
                    </td>
                    <td>{neededFor(q.eventId)}</td><td>{q.owner}</td><td data-label="Matches">{q.matchCount || ''}</td><td data-label="Priority">{done ? '' : q.score.toFixed(1)}</td><td>{STATUS[q.status]}</td>
                    <td>{!done && game && <button className="btn small" onClick={(e) => { e.stopPropagation(); play({ questionId: q.id }); }}>Play</button>}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {edit && <QuestionForm q={edit === 'new' ? undefined : edit} events={events.data ?? []} onClose={() => setEdit(null)} onDone={() => { setEdit(null); reload(); }} />}
    </>
  );
}

function QuestionForm({ q, events, onClose, onDone }: { q?: Q; events: TourEvent[]; onClose: () => void; onDone: () => void }) {
  const me = useMe();
  const { format, formats } = useFormat();
  const [f, setF] = useState({
    title: q?.title ?? '', decision: q?.decision ?? '', owner: q?.owner ?? (q ? '' : me?.name ?? ''),
    pChange: String(Math.round((q?.pChange ?? 0.3) * 100)), cost: q?.cost ?? 3, hours: String(q?.hours ?? 2),
    status: q?.status ?? 'open', answer: q?.answer ?? '', eventId: q?.eventId ?? '', format: q ? questionFormat(q) : format, pinned: q?.captainRank !== undefined, captainReason: q?.captainReason ?? '',
  });
  const [err, setErr] = useState('');
  const toast = useToast();
  const set = (patch: Partial<typeof f>) => setF((x) => ({ ...x, ...patch }));
  const save = async () => {
    setErr('');
    const body: Record<string, unknown> = { title: f.title, decision: f.decision, owner: f.owner, pChange: Number(f.pChange) / 100, cost: f.cost, hours: Number(f.hours), status: f.status, answer: f.answer, eventId: f.eventId, format: f.format };
    try {
      if (q) {
        body.captainRank = f.pinned ? (q.captainRank ?? 1) : null;
        if (f.pinned) body.captainReason = f.captainReason;
        await api(`/questions/${q.id}`, { method: 'PATCH', body });
      } else {
        const created = await api<Question>('/questions', { body });
        if (f.pinned) await api(`/questions/${created.id}`, { method: 'PATCH', body: { captainRank: 1, captainReason: f.captainReason } });
      }
      onDone();
    } catch (e: any) { setErr(e.message); }
  };
  const del = async () => { if (q && confirm('Delete this question?')) { await api(`/questions/${q.id}`, { method: 'DELETE' }); toast('Deleted'); onDone(); } };
  return (
    <Modal title={q ? 'Question' : 'Ask a question'} onClose={onClose}>
      <label className="field">Question<input className="input" value={f.title} onChange={(e) => set({ title: e.target.value })} autoFocus={!q} /></label>
      <div className="bar">
        <label className="field grow">Decision<input className="input" value={f.decision} onChange={(e) => set({ decision: e.target.value })} /></label>
        <label className="field" style={{ width: 220 }}>Needed for<select className="select" value={f.eventId} onChange={(e) => set({ eventId: e.target.value })}>
          <option value="">No event</option>
          {events.filter((e) => e.id === f.eventId || e.target || Object.keys(e.people).length).map((e) => <option key={e.id} value={e.id}>{e.name}, {fmtDate(e.start)}</option>)}
        </select></label>
      </div>
      <div className="bar">
        {formats.length > 1 && <label className="field" style={{ width: 120 }}>Format<select className="select" value={f.format} onChange={(e) => set({ format: e.target.value })}>{[...new Set([...formats, f.format])].map((x) => <option key={x} value={x}>{formatName(x)}</option>)}</select></label>}
        <label className="field grow">Owner<input className="input" value={f.owner} onChange={(e) => set({ owner: e.target.value })} /></label>
        <label className="field" style={{ width: 110 }}><span><Term tip="How likely testing is to change the decision.">Chance it changes %</Term></span><input className="input" inputMode="numeric" value={f.pChange} onChange={(e) => set({ pChange: e.target.value })} /></label>
        <label className="field" style={{ width: 120 }}><span><Term tip="How much it hurts to get this decision wrong.">Cost if wrong</Term></span><select className="select" value={f.cost} onChange={(e) => set({ cost: Number(e.target.value) })}>{COST.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
        <label className="field" style={{ width: 80 }}><span><Term tip="Hours of testing it will take to answer.">Hours</Term></span><input className="input" inputMode="decimal" value={f.hours} onChange={(e) => set({ hours: e.target.value })} /></label>
      </div>
      {q && (
        <div className="bar">
          <label className="field" style={{ width: 140 }}>Status<select className="select" value={f.status} onChange={(e) => set({ status: e.target.value as Question['status'] })}>{Object.entries(STATUS).map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
          <label className="field grow">Answer<input className="input" value={f.answer} onChange={(e) => set({ answer: e.target.value })} /></label>
        </div>
      )}
      <label className="bar small" style={{ gap: 6 }}><input type="checkbox" checked={f.pinned} onChange={(e) => set({ pinned: e.target.checked })} /><Term tip="Put it above the priority order. Say why.">Move to the top</Term></label>
      {f.pinned && <input className="input" placeholder="Reason" aria-label="Reason" value={f.captainReason} onChange={(e) => set({ captainReason: e.target.value })} />}
      {err && <div className="bad">{err}</div>}
      <div className="bar">{q && <button className="link" style={{ color: 'var(--bad)' }} onClick={del}>Delete</button>}<div className="grow" /><button className="btn primary" onClick={save}>Save</button></div>
    </Modal>
  );
}
