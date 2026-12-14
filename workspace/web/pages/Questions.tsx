import { useState } from 'react';
import { api } from '../api.ts';
import { Modal, useApi, useToast } from '../ui.tsx';
import type { Question } from '../types.ts';
import { useMe } from '../auth.tsx';

type Q = Question & { score: number };
const STATUS: Record<Question['status'], string> = { open: 'Open', testing: 'Testing', answered: 'Answered', dropped: 'Dropped' };
const COST: [number, string][] = [[1, 'Low'], [3, 'Medium'], [10, 'High']];

export function QuestionsPage() {
  const { data, reload } = useApi<Q[]>('/questions');
  const [edit, setEdit] = useState<Q | 'new' | null>(null);
  return (
    <>
      <div className="bar"><h1>Questions</h1><div className="grow" /><button className="btn primary" onClick={() => setEdit('new')}>Ask</button></div>
      {data && !data.length && <div className="card empty">No questions yet. Every test should start from one.</div>}
      {!!data?.length && (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 900 }}>
          <table className="t" style={{ minWidth: 560 }}>
            <thead><tr><th>Question</th><th style={{ width: '14%' }}>Owner</th><th style={{ width: '12%' }}>Priority</th><th style={{ width: '14%' }}>Status</th></tr></thead>
            <tbody>
              {data.map((q) => {
                const done = q.status === 'answered' || q.status === 'dropped';
                return (
                  <tr key={q.id} className="click" onClick={() => setEdit(q)} style={done ? { color: 'var(--muted)' } : undefined}>
                    <td>{q.title}{done && q.answer ? ` ${q.answer}` : ''}{q.captainRank !== undefined && !done && <div className="small muted">Moved up: {q.captainReason}</div>}</td>
                    <td>{q.owner}</td><td>{done ? '' : q.score.toFixed(1)}</td><td>{STATUS[q.status]}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {edit && <QuestionForm q={edit === 'new' ? undefined : edit} onClose={() => setEdit(null)} onDone={() => { setEdit(null); reload(); }} />}
    </>
  );
}

function QuestionForm({ q, onClose, onDone }: { q?: Q; onClose: () => void; onDone: () => void }) {
  const me = useMe();
  const [f, setF] = useState({
    title: q?.title ?? '', decision: q?.decision ?? '', owner: q?.owner ?? (q ? '' : me?.name ?? ''),
    pChange: String(Math.round((q?.pChange ?? 0.3) * 100)), cost: q?.cost ?? 3, hours: String(q?.hours ?? 2),
    status: q?.status ?? 'open', answer: q?.answer ?? '', pinned: q?.captainRank !== undefined, captainReason: q?.captainReason ?? '',
  });
  const [err, setErr] = useState('');
  const toast = useToast();
  const set = (patch: Partial<typeof f>) => setF((x) => ({ ...x, ...patch }));
  const save = async () => {
    setErr('');
    const body: Record<string, unknown> = { title: f.title, decision: f.decision, owner: f.owner, pChange: Number(f.pChange) / 100, cost: f.cost, hours: Number(f.hours), status: f.status, answer: f.answer };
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
      <label className="field">Decision it informs<input className="input" value={f.decision} onChange={(e) => set({ decision: e.target.value })} /></label>
      <div className="bar">
        <label className="field grow">Owner<input className="input" value={f.owner} onChange={(e) => set({ owner: e.target.value })} /></label>
        <label className="field" style={{ width: 110 }}>Changes it %<input className="input" inputMode="numeric" value={f.pChange} onChange={(e) => set({ pChange: e.target.value })} /></label>
        <label className="field" style={{ width: 120 }}>Cost if wrong<select className="select" value={f.cost} onChange={(e) => set({ cost: Number(e.target.value) })}>{COST.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
        <label className="field" style={{ width: 80 }}>Hours<input className="input" inputMode="decimal" value={f.hours} onChange={(e) => set({ hours: e.target.value })} /></label>
      </div>
      {q && (
        <div className="bar">
          <label className="field" style={{ width: 140 }}>Status<select className="select" value={f.status} onChange={(e) => set({ status: e.target.value as Question['status'] })}>{Object.entries(STATUS).map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
          <label className="field grow">Answer<input className="input" value={f.answer} onChange={(e) => set({ answer: e.target.value })} /></label>
        </div>
      )}
      <label className="bar small" style={{ gap: 6 }}><input type="checkbox" checked={f.pinned} onChange={(e) => set({ pinned: e.target.checked })} />Move to the top</label>
      {f.pinned && <input className="input" placeholder="Reason" aria-label="Reason" value={f.captainReason} onChange={(e) => set({ captainReason: e.target.value })} />}
      {err && <div className="bad">{err}</div>}
      <div className="bar">{q && <button className="link" style={{ color: 'var(--bad)' }} onClick={del}>Delete</button>}<div className="grow" /><button className="btn primary" onClick={save}>Save</button></div>
    </Modal>
  );
}
