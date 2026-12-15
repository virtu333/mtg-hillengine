import { useEffect, useRef, useState } from 'react';
import { api } from '../api.ts';
import { transition, type GuideBranch, type Side } from '../../shared/guide.ts';
import type { DeckLists, Entry } from '../../shared/decklist.ts';
import { go, Hint, useApi, useToast } from '../ui.tsx';
import type { DeckSummary, GuideView } from '../types.ts';
import { isFocus } from '../../shared/model.ts';
import { GuideHands } from '../hands.tsx';

type GuideFull = GuideView & { lists: DeckLists };

const branchLabel = (b: GuideBranch) => `${b.opponent === 'unknown' ? 'Unknown' : b.opponent || 'New matchup'}${b.side === 'either' ? '' : `, ${b.side}`}${b.condition ? ` (${b.condition})` : ''}`;
const swapText = (ins: Entry[], outs: Entry[]) => (ins.length || outs.length ? [...ins.map((e) => `+${e.qty} ${e.name}`), ...outs.map((e) => `−${e.qty} ${e.name}`)].join(', ') : 'No changes');

export function GuidesPage({ id }: { id?: string }) {
  const decks = useApi<DeckSummary[]>('/decks');
  const guides = useApi<GuideView[]>('/guides');
  const ours = (decks.data ?? []).filter((d) => !d.archived && d.latest).sort((a, b) => Number(isFocus(b)) - Number(isFocus(a)) || a.name.localeCompare(b.name));
  const deck = ours.find((d) => d.id === id) ?? ours[0];
  if (decks.data && !ours.length) return <><h1>Sideboarding</h1><div className="card empty">Import a deck first.</div></>;
  if (!deck || !guides.data) return <h1>Sideboarding</h1>;
  const forDeck = guides.data.filter((g) => g.deck?.id === deck.id).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  const current = forDeck.find((g) => g.deckVersionId === deck.latest?.id);
  const older = forDeck.find((g) => g.deckVersionId !== deck.latest?.id);

  const start = async (copyFrom?: string) => { await api('/guides', { body: { deckVersionId: deck.latest!.id, copyFrom } }); guides.reload(); };

  return (
    <>
      <div className="bar">
        <h1>Sideboarding</h1>
        <select className="select" aria-label="Deck" value={deck.id} onChange={(e) => go('sideboarding', e.target.value)}>{ours.map((d) => <option key={d.id} value={d.id}>{d.name} v{d.latest?.number}</option>)}</select>
      </div>
      {current ? <GuideEditor key={current.id} id={current.id} onChanged={guides.reload} /> : (
        <div className="card empty col" style={{ alignItems: 'center' }}>
          {older ? <>
            <div>The guide is for v{older.version?.number}. The deck is now v{deck.latest?.number}.</div>
            <button className="btn primary" onClick={() => start(older.id)}>Copy guide to v{deck.latest?.number}</button>
          </> : <button className="btn primary" onClick={() => start()}>Start a guide</button>}
        </div>
      )}
    </>
  );
}

export function GuideEditor({ id, onChanged }: { id: string; onChanged: () => void }) {
  const { data, setData, reload } = useApi<GuideFull>(`/guides/${id}`);
  const [sel, setSel] = useState<string | null>(null);
  const [from, setFrom] = useState('');
  const toast = useToast();
  const timer = useRef<number | undefined>(undefined);
  const pending = useRef<GuideBranch[] | null>(null);
  const seq = useRef(0);
  /** Send any unsaved edit now. Only the newest response updates the compile result. */
  const flush = useRef(async () => {});
  flush.current = async () => {
    window.clearTimeout(timer.current);
    const next = pending.current;
    if (!next) return;
    pending.current = null;
    const mine = ++seq.current;
    try {
      const g = await api<GuideView>(`/guides/${id}`, { method: 'PATCH', body: { branches: next } });
      if (mine === seq.current) setData((d) => d && { ...d, compiled: g.compiled });
    } catch (e: any) { toast(e.message); }
  };
  useEffect(() => () => { void flush.current(); }, []);
  const opponents = useApi<DeckSummary[]>('/decks').data?.filter((d) => !d.archived && d.id !== data?.deck?.id).map((d) => d.name) ?? [];
  if (!data) return null;
  const branches = data.branches;
  const b = branches.find((x) => x.id === sel) ?? branches[0];
  const result = data.compiled;
  const br = b && result?.branches.find((r) => r.branchId === b.id);
  const ro = data.frozen;

  const save = (next: GuideBranch[]) => {
    setData({ ...data, branches: next });
    pending.current = next;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => { void flush.current(); }, 400);
  };
  const update = (patch: Partial<GuideBranch>) => save(branches.map((x) => (x.id === b.id ? { ...x, ...patch } : x)));
  const add = () => { const nb: GuideBranch = { id: crypto.randomUUID(), opponent: '', side: 'either', ins: [], outs: [] }; save([...branches, nb]); setSel(nb.id); };
  const remove = () => { save(branches.filter((x) => x.id !== b.id)); setSel(null); };
  const freeze = async (on: boolean) => {
    await flush.current();
    try { await api(`/guides/${id}`, { method: 'PATCH', body: { frozen: on } }); reload(); onChanged(); toast(on ? 'Frozen' : 'Unfrozen'); }
    catch (e: any) { toast(e.message); }
  };

  const problems = [
    ...(result?.issues ?? []).map((i) => ({ ...i, where: '' })),
    ...(result?.branches ?? []).flatMap((r) => r.issues.map((i) => ({ ...i, where: branchLabel(branches.find((x) => x.id === r.branchId)!) }))),
  ];
  const fromBranch = branches.find((x) => x.id === from);
  const t = b && transition(data.lists, fromBranch ?? null, b);

  return (
    <>
      <div className="bar" style={{ marginTop: -8 }}>
        <div className="col" style={{ gap: 4 }}>
          {problems.map((p, i) => <div key={i} className={p.level === 'error' ? 'bad' : 'warn'}>{p.where ? `${p.where}: ` : ''}{p.message}</div>)}
        </div>
        <div className="grow" />
        {!ro && <button className="btn" onClick={add}>Add matchup</button>}
        <Hint tip={ro ? 'Allow edits again. Packets keep the copy they were made with.' : 'Lock the guide so it can go in an event packet.'}><button className="btn" onClick={() => freeze(!ro)}>{ro ? 'Unfreeze' : 'Freeze'}</button></Hint>
      </div>
      <div className="row">
        <nav className="list" aria-label="Matchups" style={{ maxWidth: 260 }}>
          {branches.map((x) => {
            const bad = result?.branches.find((r) => r.branchId === x.id)?.issues.some((i) => i.level === 'error');
            return <button key={x.id} className={x.id === b?.id ? 'on' : ''} onClick={() => setSel(x.id)} style={bad ? { color: 'var(--bad)' } : undefined}>{branchLabel(x)}</button>;
          })}
        </nav>
        {b && (
          <section className="card col" style={{ flex: '999 1 460px', maxWidth: 680, gap: 18 }}>
            <datalist id="opponents">{['unknown', ...opponents].map((o) => <option key={o} value={o} />)}</datalist>
            <div className="bar" style={{ gap: 8 }}>
              <input className="input grow" list="opponents" aria-label="Opponent" placeholder="Opponent" value={b.opponent} disabled={ro} onChange={(e) => update({ opponent: e.target.value })} />
              <select className="select" aria-label="Play or draw" value={b.side} disabled={ro} onChange={(e) => update({ side: e.target.value as Side })}><option value="either">Play or draw</option><option value="play">On the play</option><option value="draw">On the draw</option></select>
              <Hint tip="When this plan applies, such as 'if they show Duress'."><input className="input" style={{ width: 160 }} aria-label="Condition" placeholder="Condition" value={b.condition ?? ''} disabled={ro} onChange={(e) => update({ condition: e.target.value || undefined })} /></Hint>
            </div>
            <div className="row" style={{ gap: 32 }}>
              <SwapList title="In" pool={data.lists.side} entries={b.ins} ro={ro} onChange={(ins) => update({ ins })} />
              <SwapList title="Out" pool={data.lists.main} entries={b.outs} ro={ro} onChange={(outs) => update({ outs })} />
            </div>
            <textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={2} placeholder="Notes" aria-label="Notes" value={b.note ?? ''} disabled={ro} onChange={(e) => update({ note: e.target.value || undefined })} />
            <div style={{ borderTop: '1px solid var(--line)', paddingTop: 14 }} className="bar">
              <Hint tip="See the swaps from game 1's list, or from another plan if you're already boarded."><select className="select" aria-label="Coming from" value={from} onChange={(e) => setFrom(e.target.value)}>
                <option value="">From game 1</option>
                {branches.filter((x) => x.id !== b.id).map((x) => <option key={x.id} value={x.id}>From {branchLabel(x)}</option>)}
              </select></Hint>
              {t && <span>{swapText(t.ins, t.outs)}</span>}
              <div className="grow" />
              {br && <span className="small muted">{br.size} cards</span>}
              {!ro && <button className="link small" style={{ color: 'var(--bad)' }} onClick={remove}>Remove</button>}
            </div>
            {data.deck && b.opponent.trim() && <GuideHands deckId={data.deck.id} branch={b} lists={data.lists} />}
          </section>
        )}
      </div>
    </>
  );
}

function SwapList({ title, pool, entries, ro, onChange }: { title: string; pool: Entry[]; entries: Entry[]; ro: boolean; onChange: (e: Entry[]) => void }) {
  const unused = pool.filter((p) => !entries.some((e) => e.name === p.name));
  const set = (i: number, patch: Partial<Entry>) => onChange(entries.map((e, j) => (j === i ? { ...e, ...patch } : e)));
  return (
    <div className="col" style={{ flex: '1 1 220px', gap: 8 }}>
      <div className="small muted">{title} · {entries.reduce((n, e) => n + e.qty, 0)}</div>
      {entries.map((e, i) => (
        <div key={e.name} className="bar" style={{ gap: 8 }}>
          <span className="grow">{e.name}</span>
          <input className="input" type="number" min={0} max={pool.find((p) => p.name === e.name)?.qty ?? 4} aria-label={`${e.name} count`} style={{ width: 64, height: 32 }} value={e.qty} disabled={ro}
            onChange={(ev) => { const q = Number(ev.target.value); if (q <= 0) onChange(entries.filter((_, j) => j !== i)); else set(i, { qty: q }); }} />
        </div>
      ))}
      {!ro && unused.length > 0 && (
        <select className="select" aria-label={`Add to ${title}`} value="" onChange={(e) => { const p = pool.find((x) => x.name === e.target.value); if (p) onChange([...entries, { name: p.name, qty: p.qty }]); }} style={{ height: 32, color: 'var(--muted)' }}>
          <option value="">Add a card</option>
          {unused.map((p) => <option key={p.name} value={p.name}>{p.qty} {p.name}</option>)}
        </select>
      )}
    </div>
  );
}
