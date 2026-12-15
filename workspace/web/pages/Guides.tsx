import { useEffect, useRef, useState } from 'react';
import { api, ApiError } from '../api.ts';
import { transition, type GuideBranch, type Side } from '../../shared/guide.ts';
import type { DeckLists, Entry } from '../../shared/decklist.ts';
import { go, Hint, useApi, useToast } from '../ui.tsx';
import type { DeckSummary, GuideView } from '../types.ts';
import type { GuideSave } from '../../shared/model.ts';
import { isFocus } from '../../shared/model.ts';
import { GuideHands } from '../hands.tsx';

type GuideFull = GuideView & { lists: DeckLists };

const branchLabel = (b: GuideBranch) => `${b.opponent === 'unknown' ? 'Unknown' : b.opponent || 'New matchup'}${b.side === 'either' ? '' : `, ${b.side}`}${b.condition ? ` (${b.condition})` : ''}`;
const swapText = (ins: Entry[], outs: Entry[]) => (ins.length || outs.length ? [...ins.map((e) => `+${e.qty} ${e.name}`), ...outs.map((e) => `−${e.qty} ${e.name}`)].join(', ') : 'No changes');

export function GuidesPage({ id }: { id?: string }) {
  const decks = useApi<DeckSummary[]>('/decks');
  const guides = useApi<GuideView[]>('/guides');
  const [started, setStarted] = useState<{ versionId: string; id: string } | null>(null);
  const ours = (decks.data ?? []).filter((d) => !d.archived && d.latest).sort((a, b) => Number(isFocus(b)) - Number(isFocus(a)) || a.name.localeCompare(b.name));
  const deck = ours.find((d) => d.id === id) ?? ours[0];
  if (decks.data && !ours.length) return <><h1>Sideboarding</h1><div className="card empty">Import a deck first.</div></>;
  if (!deck || !guides.data) return <h1>Sideboarding</h1>;
  const forDeck = guides.data.filter((g) => g.deck?.id === deck.id).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  const current = forDeck.find((g) => g.deckVersionId === deck.latest?.id) ?? (started && started.versionId === deck.latest?.id ? { id: started.id } : undefined);
  const older = forDeck.find((g) => g.deckVersionId !== deck.latest?.id);

  const start = async (copyFrom?: string) => { const g = await api<{ id: string }>('/guides', { body: { deckVersionId: deck.latest!.id, copyFrom } }); setStarted({ versionId: deck.latest!.id, id: g.id }); guides.reload(); };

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

const when = (iso: string) => new Date(iso).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });

/** A teammate changed a matchup this editor was changing: theirs, and ours that was refused. */
interface Clash { id: string; message: string; mine: GuideBranch | null; theirs: GuideBranch | null }

export function GuideEditor({ id, onChanged }: { id: string; onChanged: () => void }) {
  const [data, setData] = useState<GuideFull>();
  const [sel, setSel] = useState<string | null>(null);
  const [from, setFrom] = useState('');
  const [clash, setClash] = useState<Clash | null>(null);
  const [history, setHistory] = useState<GuideSave[] | null>(null);
  const toast = useToast();
  const timer = useRef<number | undefined>(undefined);
  /** Each matchup as the server last had it: what a save says it is changing. */
  const bases = useRef(new Map<string, GuideBranch>());
  /** Matchups changed here and not sent yet; null = removed. */
  const pending = useRef(new Map<string, GuideBranch | null>());
  const seq = useRef(0);
  const load = useRef(async () => {});
  load.current = async () => {
    try {
      const d = await api<GuideFull>(`/guides/${id}`);
      bases.current = new Map(d.branches.map((x) => [x.id, x]));
      pending.current.clear();
      setClash(null);
      setData(d);
    } catch (e: any) { toast(e.message); }
  };
  useEffect(() => { void load.current(); }, [id]);
  const reload = () => void load.current();
  const openHistory = async () => {
    try { setHistory(await api<GuideSave[]>(`/guides/${id}/history`)); } catch (e: any) { toast(e.message); }
  };
  /** Send each changed matchup now, saying what it was. Only the newest response updates the compile result. */
  const flush = useRef(async () => {});
  flush.current = async () => {
    window.clearTimeout(timer.current);
    const changes = [...pending.current];
    pending.current.clear();
    for (const [bid, branch] of changes) {
      const base = bases.current.get(bid) ?? null;
      const mine = ++seq.current;
      try {
        const body = branch ? { branch, base } : { removeBranch: bid, base };
        const g = await api<GuideView>(`/guides/${id}`, { method: 'PATCH', body });
        if (branch) bases.current.set(bid, branch);
        else bases.current.delete(bid);
        // Any save makes the guide no longer "just started": keep updatedAt current so History and
        // Freeze stay shown if every matchup is removed later.
        setData((d) => d && { ...d, updatedAt: g.updatedAt > d.updatedAt ? g.updatedAt : d.updatedAt, ...(mine === seq.current ? { compiled: g.compiled } : {}) });
      } catch (e: any) {
        const body = e instanceof ApiError ? (e.body as { conflict?: boolean; branch?: GuideBranch | null } | undefined) : undefined;
        if (body?.conflict) setClash({ id: bid, message: e.message, mine: branch, theirs: body.branch ?? null });
        else toast(e.message);
      }
    }
  };
  useEffect(() => () => { void flush.current(); }, []);
  /** Settle a clash: take their matchup, or send ours over it. */
  const settle = async (keepMine: boolean) => {
    if (!clash || !data) return;
    const { id: bid, mine, theirs } = clash;
    setClash(null);
    if (theirs) bases.current.set(bid, theirs);
    else bases.current.delete(bid);
    if (keepMine) {
      pending.current.set(bid, mine);
      await flush.current();
      return;
    }
    pending.current.delete(bid);
    const rest = data.branches.filter((x) => x.id !== bid);
    const at = data.branches.findIndex((x) => x.id === bid);
    const branches = theirs ? (at >= 0 ? data.branches.map((x) => (x.id === bid ? theirs : x)) : [...rest, theirs]) : rest;
    setData({ ...data, branches });
  };
  const restore = async (saveId: string) => {
    await flush.current();
    try { await api(`/guides/${id}/restore`, { body: { saveId } }); setHistory(null); await load.current(); onChanged(); toast('Restored'); }
    catch (e: any) { toast(e.message); }
  };
  const opponents = useApi<DeckSummary[]>('/decks').data?.filter((d) => !d.archived && d.id !== data?.deck?.id).map((d) => d.name) ?? [];
  if (!data) return null;
  const branches = data.branches;
  const b = branches.find((x) => x.id === sel) ?? branches[0];
  const result = data.compiled;
  const br = b && result?.branches.find((r) => r.branchId === b.id);
  const ro = data.frozen;
  // Just started and nothing written yet: nothing to lock or look back on. A guide that was
  // emptied later keeps History (to restore it) and Freeze/Unfreeze.
  const blank = !data.frozen && data.updatedAt === data.createdAt && data.branches.every((x) => !x.ins.length && !x.outs.length && !x.note?.trim() && !x.condition?.trim() && x.opponent === 'unknown');

  /** Show the change now; send the changed matchup after a short pause in typing. */
  const save = (next: GuideBranch[], changed: GuideBranch | null, bid: string) => {
    setData({ ...data, branches: next });
    pending.current.set(bid, changed);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => { void flush.current(); }, 400);
  };
  const update = (patch: Partial<GuideBranch>) => { const nb = { ...b, ...patch }; save(branches.map((x) => (x.id === b.id ? nb : x)), nb, b.id); };
  const add = () => { const nb: GuideBranch = { id: crypto.randomUUID(), opponent: '', side: 'either', ins: [], outs: [] }; save([...branches, nb], nb, nb.id); setSel(nb.id); };
  const remove = () => { save(branches.filter((x) => x.id !== b.id), null, b.id); setSel(null); };
  const freeze = async (on: boolean) => {
    await flush.current();
    try { await api(`/guides/${id}`, { method: 'PATCH', body: { frozen: on } }); reload(); onChanged(); toast(on ? 'Locked' : 'Unlocked'); }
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
        {!blank && <button className="btn" onClick={() => (history ? setHistory(null) : void openHistory())}>History</button>}
        {!ro && <button className="btn" onClick={add}>Add matchup</button>}
        {!blank && <Hint tip={ro ? 'Allow edits again. Final lists keep the copy they were made with.' : 'Stop edits, so the guide can go with a final list.'}><button className="btn" onClick={() => freeze(!ro)}>{ro ? 'Unlock' : 'Lock'}</button></Hint>}
      </div>
      {clash && (
        <div className="card bar" role="alert" style={{ gap: 12 }}>
          <span className="grow">{clash.message}</span>
          <button className="btn" onClick={() => void settle(false)}>Use theirs</button>
          <button className="btn" onClick={() => void settle(true)}>Keep mine</button>
        </div>
      )}
      {history && (
        <div className="card col" style={{ gap: 6 }}>
          {history.length === 0 && <span className="muted">No earlier versions yet.</span>}
          {history.map((h) => (
            <div key={h.id} className="bar" style={{ gap: 12 }}>
              <span className="grow">{when(h.at)}{h.by ? ` · ${h.by}` : ''} · {h.branches.length} {h.branches.length === 1 ? 'matchup' : 'matchups'}</span>
              {!ro && <button className="link small" onClick={() => void restore(h.id)}>Restore</button>}
            </div>
          ))}
        </div>
      )}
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
