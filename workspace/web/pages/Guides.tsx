import { useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api.ts';
import { GuideSaver } from '../guideSaver.ts';
import { transition, type GuideBranch, type Side } from '../../shared/guide.ts';
import { cardKey } from '../../shared/cards.ts';
import { count, type DeckLists, type Entry } from '../../shared/decklist.ts';
import { Hint, Menu, Modal, rec, useApi, usePhone, useToast } from '../ui.tsx';
import type { DeckSummary, GuideView } from '../types.ts';
import type { GuideSave } from '../../shared/model.ts';
import { COUNTED_MODES } from '../../shared/model.ts';
import type { Matrix } from '../../shared/analytics.ts';
import { drawable, p100, teamRates, useOutsideRates, useWidth } from '../rates.tsx';
import { GuideHands, useGuideHands } from '../hands.tsx';

type GuideFull = GuideView & { lists: DeckLists };
type Zone = 'outs' | 'ins';

const isUnknown = (name: string) => name.trim().toLowerCase() === 'unknown';
const ANY = 'Anything else';
const oppName = (b: GuideBranch) => (isUnknown(b.opponent) ? ANY : b.opponent.trim() || 'New matchup');
/** When a plan applies, beyond the opponent: "on the play, saw Glissa". */
const oppWhen = (b: GuideBranch) => [b.side === 'either' ? '' : `on the ${b.side}`, b.condition?.trim()].filter(Boolean).join(', ');
const branchLabel = (b: GuideBranch) => [oppName(b), oppWhen(b)].filter(Boolean).join(', ');
const swapText = (ins: Entry[], outs: Entry[]) => (ins.length || outs.length ? [...ins.map((e) => `+${e.qty} ${e.name}`), ...outs.map((e) => `−${e.qty} ${e.name}`)].join(', ') : 'No changes');
const qtyIn = (entries: Entry[], name: string) => entries.reduce((n, e) => n + (cardKey(e.name) === cardKey(name) ? e.qty : 0), 0);
const setQty = (entries: Entry[], name: string, qty: number): Entry[] => {
  const at = entries.findIndex((e) => cardKey(e.name) === cardKey(name));
  if (qty <= 0) return entries.filter((e) => cardKey(e.name) !== cardKey(name));
  return at < 0 ? [...entries, { name, qty }] : entries.map((e, i) => (i === at ? { ...e, qty } : e)).filter((e, i) => i === at || cardKey(e.name) !== cardKey(name));
};

/** Guides live on each deck's page; old links to this one go there. */
export function GuidesPage({ id }: { id?: string }) {
  useEffect(() => { window.location.replace(id ? `#/decks/${encodeURIComponent(id)}/guide` : '#/decks'); }, [id]);
  return null;
}

const when = (iso: string) => new Date(iso).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });

/** One saver per guide while the page is open, so an unsaved change outlives the editor. */
const savers = new Map<string, GuideSaver<GuideView>>();
const saverOf = (id: string) => {
  let s = savers.get(id);
  if (!s) savers.set(id, (s = new GuideSaver((body) => api<GuideView>(`/guides/${id}`, { method: 'PATCH', body }))));
  return s;
};
// Closing the tab with an unsaved change asks first.
window.addEventListener('beforeunload', (e) => { if ([...savers.values()].some((s) => s.dirty)) e.preventDefault(); });

export function GuideEditor({ id, at, onChanged }: { id: string; at?: string; onChanged: () => void }) {
  const [data, setData] = useState<GuideFull>();
  const phone = usePhone();
  const [sel, setSel] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  /** Main deck cards given a row here that no plan takes out yet. */
  const [extra, setExtra] = useState<string[]>([]);
  const [history, setHistory] = useState<GuideSave[] | null>(null);
  const toast = useToast();
  const saver = saverOf(id);
  const [, redraw] = useState(0);
  const load = useRef(async () => {});
  load.current = async () => {
    try {
      // A save still on its way (the editor was just closed) lands first, or this would show the text before it.
      await saver.flush();
      const d = await api<GuideFull>(`/guides/${id}`);
      setData({ ...d, branches: saver.loaded(d.branches) });
    } catch (e: any) { toast(e.message); }
  };
  useEffect(() => { void load.current(); }, [id]);
  const reload = () => void load.current();
  const openHistory = async () => {
    try { setHistory(await api<GuideSave[]>(`/guides/${id}/history`)); } catch (e: any) { toast(e.message); }
  };
  useEffect(() => {
    // Any save makes the guide no longer "just started": keep updatedAt current so History and
    // Freeze stay shown if every matchup is removed later.
    saver.onSaved = (g) => setData((d) => d && { ...d, updatedAt: g.updatedAt > d.updatedAt ? g.updatedAt : d.updatedAt, compiled: g.compiled });
    saver.onState = () => redraw((n) => n + 1);
    return () => { saver.onSaved = () => {}; saver.onState = () => {}; void saver.flush(); };
  }, [saver]);
  const clash = saver.clash;
  /** Settle a clash: take their matchup, or send ours over it. */
  const settle = async (keepMine: boolean) => {
    if (!clash || !data) return;
    const { id: bid, theirs } = clash;
    if (!keepMine) {
      const rest = data.branches.filter((x) => x.id !== bid);
      const at = data.branches.findIndex((x) => x.id === bid);
      setData({ ...data, branches: theirs ? (at >= 0 ? data.branches.map((x) => (x.id === bid ? theirs : x)) : [...rest, theirs]) : rest });
    }
    await saver.settle(keepMine);
  };
  const restore = async (saveId: string) => {
    // Locking or restoring with a change unsaved would leave it behind.
    if (!(await saver.flush())) { toast('Your last change is not saved yet.'); return; }
    try { await api(`/guides/${id}/restore`, { body: { saveId } }); setHistory(null); await load.current(); onChanged(); toast('Restored'); }
    catch (e: any) { toast(e.message); }
  };
  const decks = useApi<DeckSummary[]>('/decks').data;
  const facts = useOpponents(data?.deck?.id, decks);
  const loaded = !!data;
  // A link can name the matchup to open.
  useEffect(() => {
    const b = at && data?.branches.find((x) => x.opponent.trim().toLowerCase() === at.toLowerCase());
    if (b) setSel(b.id);
  }, [at, loaded]);
  if (!data) return null;
  const branches = data.branches;
  const share = (b: GuideBranch) => (isUnknown(b.opponent) ? -1 : facts(b.opponent)?.share ?? 0);
  // The most played opponents first, the plan for unknown decks last.
  const shown = [...branches].sort((x, y) => share(y) - share(x) || (x.opponent === y.opponent ? 0 : branches.findIndex((b) => b.opponent === x.opponent) - branches.findIndex((b) => b.opponent === y.opponent)));
  const result = data.compiled;
  const ro = data.frozen;
  // Just started and nothing written yet: nothing to lock or look back on. A guide that was
  // emptied later keeps History (to restore it) and Freeze/Unfreeze.
  const blank = !data.frozen && data.updatedAt === data.createdAt && data.branches.every((x) => !x.ins.length && !x.outs.length && !x.note?.trim() && !x.condition?.trim() && x.opponent === 'unknown');

  /** Show the change now; send the changed matchup after a short pause in typing. */
  const save = (next: GuideBranch[], changed: GuideBranch | null, bid: string) => {
    setData({ ...data, branches: next });
    saver.change(bid, changed);
  };
  const update = (bid: string, patch: Partial<GuideBranch>) => {
    const old = branches.find((x) => x.id === bid);
    if (!old) return;
    const nb = { ...old, ...patch };
    save(branches.map((x) => (x.id === bid ? nb : x)), nb, bid);
  };
  const add = (opponent: string) => {
    const nb: GuideBranch = { id: crypto.randomUUID(), opponent, side: 'either', ins: [], outs: [] };
    save([...branches, nb], nb, nb.id); setSel(nb.id);
    if (!opponent) setEditing(nb.id);
  };
  const remove = (bid: string) => { save(branches.filter((x) => x.id !== bid), null, bid); setEditing(null); setSel(null); };
  const freeze = async (on: boolean) => {
    // Locking or restoring with a change unsaved would leave it behind.
    if (!(await saver.flush())) { toast('Your last change is not saved yet.'); return; }
    try { await api(`/guides/${id}`, { method: 'PATCH', body: { frozen: on } }); reload(); onChanged(); toast(on ? 'Locked' : 'Unlocked'); }
    catch (e: any) { toast(e.message); }
  };

  const problems = [
    ...(result?.issues ?? []).map((i) => ({ ...i, where: '' })),
    ...(result?.branches ?? []).flatMap((r) => {
      const x = branches.find((y) => y.id === r.branchId);
      if (!x) return [];
      // An uneven swap says it all in one line; the sizes it leads to are the same problem again.
      const uneven = r.issues.find((i) => i.level === 'warning');
      const level = r.issues.some((i) => i.level === 'error') ? 'error' : 'warning';
      return [...r.issues.filter((i) => !uneven || i.card), ...(uneven ? [{ ...uneven, level } as const] : [])].map((i) => ({ ...i, where: branchLabel(x) }));
    }),
  ];
  const sizes = new Set(result?.branches.map((r) => r.size));
  const edited = branches.find((x) => x.id === editing);
  // Decks in the field with no plan yet, most played first.
  const missing = (decks ?? []).filter((d) => !d.archived && d.id !== data.deck?.id && d.format === facts.format && !branches.some((b) => b.opponent.trim().toLowerCase() === d.name.toLowerCase()))
    .sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0)).slice(0, 9);
  const view: ViewProps = {
    lists: data.lists, branches: shown, sel, setSel, ro, facts, extra, addRow: (name) => setExtra((x) => [...x, name]),
    set: (b, zone, name, qty) => update(b.id, { [zone]: setQty(b[zone], name, qty) }),
    note: (b, note) => update(b.id, { note: note || undefined }),
    open: setEditing,
    bad: (bid) => !!result?.branches.find((r) => r.branchId === bid)?.issues.length,
  };
  const actions = (
    <div className="bar noprint guide-actions">
      {!ro && (
        <Menu label="Add a matchup" button="Add a matchup">
          {!branches.some((b) => isUnknown(b.opponent)) && <button onClick={() => add('unknown')}>{ANY}</button>}
          {missing.map((d) => <button key={d.id} onClick={() => add(d.name)}>{d.name}</button>)}
          <button onClick={() => add('')}>Another deck</button>
        </Menu>
      )}
      {!blank && <button className="btn" onClick={() => (history ? setHistory(null) : void openHistory())}>History</button>}
      {!blank && !phone && <button className="btn" onClick={() => window.print()}>Print</button>}
      {!blank && <Hint tip={ro ? 'Allow edits again. Final lists keep the copy they were made with.' : 'Stop edits, so the guide can go with a final list.'}><button className="btn" onClick={() => freeze(!ro)}>{ro ? 'Unlock' : 'Lock'}</button></Hint>}
    </div>
  );

  return (
    <div className="guide">
      <div className="guide-top">
        <div className="col grow" style={{ gap: 4 }}>
          <strong className="print-only">Sideboard guide, version {data.version?.number}</strong>
          {problems.map((p, i) => <div key={i} className={p.level === 'error' ? 'bad' : 'warn'}>{p.where ? `${p.where}: ` : ''}{p.message}</div>)}
          {!problems.length && !blank && sizes.size === 1 && <span className="muted">Every plan ends at {[...sizes][0]} cards.{!ro && !phone && <span className="noprint"> Click a number to change it.</span>}</span>}
        </div>
        {!phone && actions}
      </div>
      {clash && (
        <div className="card bar" role="alert" style={{ gap: 12 }}>
          <span className="grow">{clash.message}</span>
          <button className="btn" onClick={() => void settle(false)}>Use theirs</button>
          <button className="btn" onClick={() => void settle(true)}>Keep mine</button>
        </div>
      )}
      {saver.problem && (
        <div className="card conn-line" role="status" style={{ marginBottom: 0 }}>
          {saver.problem.retrying ? 'Not saved yet. Trying again… ' : `Not saved. ${saver.problem.message} `}<button className="link" onClick={() => void saver.flush()}>Retry now</button>
        </div>
      )}
      {history && (
        <div className="card col noprint" style={{ gap: 6 }}>
          {history.length === 0 && <span className="muted">No earlier versions yet.</span>}
          {history.map((h) => (
            <div key={h.id} className="bar" style={{ gap: 12 }}>
              <span className="grow">{when(h.at)}{h.by ? ` · ${h.by}` : ''} · {h.branches.length} {h.branches.length === 1 ? 'matchup' : 'matchups'}</span>
              {!ro && <button className="link small" onClick={() => void restore(h.id)}>Restore</button>}
            </div>
          ))}
        </div>
      )}
      {!shown.length ? <div className="empty">No matchups in this guide.</div> : phone ? <OnePlan {...view} deckId={data.deck?.id} /> : <GuideTable {...view} deckId={data.deck?.id} />}
      {phone && actions}
      {edited && (
        <Modal title={branchLabel(edited)} onClose={() => setEditing(null)}>
          <datalist id="opponents">{[ANY, ...(decks ?? []).filter((d) => !d.archived && d.id !== data.deck?.id).map((d) => d.name)].map((o) => <option key={o} value={o} />)}</datalist>
          <div className="plan-fields">
            <label className="field">Opponent<input className="input" list="opponents" placeholder="Deck name" autoFocus={!edited.opponent} value={isUnknown(edited.opponent) ? ANY : edited.opponent} disabled={ro} onChange={(e) => update(edited.id, { opponent: e.target.value === ANY ? 'unknown' : e.target.value })} /></label>
            <label className="field">Play or draw<select className="select" value={edited.side} disabled={ro} onChange={(e) => update(edited.id, { side: e.target.value as Side })}><option value="either">Either</option><option value="play">On the play</option><option value="draw">On the draw</option></select></label>
            <label className="field">Only when<input className="input" placeholder="They show Duress" value={edited.condition ?? ''} disabled={ro} onChange={(e) => update(edited.id, { condition: e.target.value || undefined })} /></label>
          </div>
          {!phone && <ComingFrom lists={data.lists} branches={shown} b={edited} />}
          {!phone && data.deck && edited.opponent.trim() && <GuideHands deckId={data.deck.id} branch={edited} lists={data.lists} />}
          <div className="bar">
            {!ro && <button className="link" style={{ color: 'var(--bad)' }} onClick={() => remove(edited.id)}>Remove this matchup</button>}
            <div className="grow" />
            <button className="btn primary" onClick={() => setEditing(null)}>Done</button>
          </div>
        </Modal>
      )}
    </div>
  );
}

interface Facts { share?: number; outside?: number; ours?: string }
type FactsOf = ((opponent: string) => Facts | undefined) & { format: string };

/** What is known about each opponent: its share of the field, and this deck's results against it. */
function useOpponents(deckId: string | undefined, decks: DeckSummary[] | undefined): FactsOf {
  const format = decks?.find((d) => d.id === deckId)?.format ?? 'standard';
  const outside = useOutsideRates(format);
  const matrix = useApi<Matrix>(`/analytics/matrix?modes=${COUNTED_MODES}&current=0&format=${format}`).data;
  return useMemo(() => {
    const team = matrix && teamRates(matrix);
    const out = outside?.rows.find((r) => r.deck.id === deckId)?.rates, ours = team?.rows.find((r) => r.deck.id === deckId)?.rates;
    const byName = new Map((decks ?? []).filter((d) => !d.archived && (d.format ?? 'standard') === format).map((d) => [d.name.toLowerCase(), d]));
    const of = (opponent: string): Facts | undefined => {
      const d = byName.get(opponent.trim().toLowerCase());
      if (!d) return undefined;
      const o = out?.[d.id], t = ours?.[d.id];
      return { share: d.fieldShare, outside: drawable(o) ? o.p : undefined, ours: t?.n ? rec({ w: t.w!, l: t.l!, d: t.d! }) : undefined };
    };
    return Object.assign(of, { format });
  }, [decks, outside, matrix, deckId, format]);
}

interface ViewProps {
  lists: DeckLists; branches: GuideBranch[]; sel: string | null; setSel: (id: string) => void; ro: boolean; facts: FactsOf;
  extra: string[]; addRow: (name: string) => void;
  set: (b: GuideBranch, zone: Zone, name: string, qty: number) => void;
  note: (b: GuideBranch, note: string) => void;
  open: (id: string) => void;
  bad: (id: string) => boolean;
}

/** The cards a plan can move, in list order. Cards a plan names that the list no longer has come last, so they can be taken off. */
function rowsOf(pool: Entry[], branches: GuideBranch[], zone: Zone, keep: (e: Entry) => boolean): Entry[] {
  const seen = new Set<string>(), rows: Entry[] = [];
  for (const e of pool) if (!seen.has(cardKey(e.name))) { seen.add(cardKey(e.name)); const row = { name: e.name, qty: qtyIn(pool, e.name) }; if (keep(row)) rows.push(row); }
  for (const e of branches.flatMap((b) => b[zone])) if (!seen.has(cardKey(e.name))) { seen.add(cardKey(e.name)); rows.push({ name: e.name, qty: 0 }); }
  return rows;
}

/** The whole guide at once: cards down the side, opponents across, and how many go out or come in where they meet. */
function GuideTable({ deckId, lists, branches, sel, ro, facts, extra, addRow, set, note, open, bad }: ViewProps & { deckId?: string }) {
  const hands = useGuideHands(deckId);
  const outs = rowsOf(lists.main, branches, 'outs', (e) => branches.some((b) => qtyIn(b.outs, e.name)) || extra.includes(e.name));
  const ins = rowsOf(lists.side, branches, 'ins', () => true);
  const rest = lists.main.filter((e) => !outs.some((o) => cardKey(o.name) === cardKey(e.name)));
  const [box, width] = useWidth<HTMLDivElement>();
  const min = 214 + branches.length * 126;
  useEffect(() => { if (sel) box.current?.querySelector(`[data-plan="${sel}"]`)?.scrollIntoView({ block: 'nearest', inline: 'center' }); }, [sel]);
  const on = (b: GuideBranch) => (b.id === sel ? 'on' : undefined);
  const section = (title: string, zone: Zone, rows: Entry[]) => (
    <tbody>
      <tr className="g-sec"><th scope="rowgroup">{title}</th>{branches.map((b) => <td key={b.id} className={on(b)}>{count(b[zone]) || ''}</td>)}</tr>
      {rows.map((e) => (
        <tr key={e.name} className={zone === 'outs' && !branches.some((b) => qtyIn(b.outs, e.name)) ? 'noprint' : undefined}>
          <th scope="row"><span className="g-have">{e.qty}</span><span className="g-card">{e.name}</span></th>
          {branches.map((b) => <td key={b.id} className={on(b)}><Count zone={zone} n={qtyIn(b[zone], e.name)} max={e.qty} label={`${e.name} against ${branchLabel(b)}`} ro={ro} onSet={(q) => set(b, zone, e.name, q)} /></td>)}
        </tr>
      ))}
      {zone === 'outs' && !ro && rest.length > 0 && <tr className="noprint"><th scope="row"><AddCard cards={rest} onAdd={addRow} /></th>{branches.map((b) => <td key={b.id} className={on(b)} />)}</tr>}
    </tbody>
  );
  return (
    <div className="scroll g-scroll" ref={box}>
      <table className={`g-table${width < min ? ' wide' : ''}`} style={{ minWidth: min }}>
        <thead>
          <tr>
            <th scope="col"><span className="sr-only">Card</span></th>
            {branches.map((b) => {
              const f = facts(b.opponent);
              return (
                <th key={b.id} scope="col" data-plan={b.id} className={on(b)}>
                  <button onClick={() => open(b.id)} title="Open this matchup" className={bad(b.id) ? 'warn' : undefined}>
                    <span className="g-opp">{oppName(b)}</span>
                    {oppWhen(b) && <span>{oppWhen(b)}</span>}
                    {f?.share ? <span>{p100(f.share)}% of field</span> : null}
                    {f && (f.outside !== undefined || f.ours) && <span className="g-wins">{f.outside !== undefined && <span>wins {p100(f.outside)}%{f.ours && ','}</span>} {f.ours && <span>ours {f.ours}</span>}</span>}
                  </button>
                </th>
              );
            })}
          </tr>
        </thead>
        {section('Take out', 'outs', outs)}
        {section('Bring in', 'ins', ins)}
        <tbody>
          <tr className="g-notes">
            <th scope="row">Remember</th>
            {branches.map((b) => <td key={b.id} className={on(b)}><Note b={b} ro={ro} onChange={(t) => note(b, t)} /></td>)}
          </tr>
          {branches.some((b) => hands(b)) && (
            <tr className="g-hands noprint">
              <th scope="row">Hands</th>
              {branches.map((b) => <td key={b.id} className={on(b)}>{hands(b) ? <button className="link" onClick={() => open(b.id)}>{hands(b)} {hands(b) === 1 ? 'example' : 'examples'}</button> : null}</td>)}
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}

const Note = ({ b, ro, onChange }: { b: GuideBranch; ro: boolean; onChange: (note: string) => void }) => (ro
  ? <div className="g-note">{b.note}</div>
  : <textarea className="g-note" rows={3} placeholder="Add a note" aria-label={`Note against ${branchLabel(b)}`} value={b.note ?? ''} onChange={(e) => onChange(e.target.value)} />);

const AddCard = ({ cards, onAdd }: { cards: Entry[]; onAdd: (name: string) => void }) => (
  <select className="g-add" aria-label="Add a card to take out" value="" onChange={(e) => { if (e.target.value) onAdd(e.target.value); }}>
    <option value="">Add a card</option>
    {cards.map((p) => <option key={p.name} value={p.name}>{p.qty} {p.name}</option>)}
  </select>
);

/** How many copies move. A click (or Enter) offers the counts there are; typing a digit sets it. */
function Count({ zone, n, max, label, ro, onSet, big }: { zone: Zone; n: number; max: number; label: string; ro: boolean; onSet: (q: number) => void; big?: boolean }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const back = useRef(false);
  useEffect(() => {
    if (open) (box.current?.querySelector('[aria-pressed="true"], input') as HTMLElement | null)?.focus();
    else if (back.current) { back.current = false; box.current?.querySelector('button')?.focus(); }
  }, [open]);
  const text = n ? `${zone === 'ins' ? '+' : '−'}${n}` : '';
  const tone = n ? ` ${zone}` : '';
  if (ro) return <span className={`g-n${tone}`}>{text}</span>;
  const top = Math.max(max, n);
  const close = () => { back.current = true; setOpen(false); };
  const pick = (q: number) => { if (q !== n) onSet(q); close(); };
  const digit = (e: React.KeyboardEvent) => { if (/^[0-9]$/.test(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); pick(Math.min(Number(e.key), top)); return true; } return false; };
  return (
    <span ref={box} className={`g-count${open ? ' open' : ''}`} onBlur={(e) => { if (open && !e.currentTarget.contains(e.relatedTarget)) setOpen(false); }}
      onKeyDown={(e) => { if (e.key === 'Escape' && open) { e.stopPropagation(); close(); } }}>
      {!open ? (
        <button className={`g-n${tone}`} aria-label={`${zone === 'ins' ? 'Bring in' : 'Take out'} ${n} ${label}`} onClick={() => setOpen(true)} onKeyDown={digit}>{text}</button>
      ) : top <= 4 ? (
        <span className={`g-pick${big ? ' big' : ''}`} role="group" aria-label={label} onKeyDown={(e) => {
          if (digit(e)) return;
          const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
          const bs = [...e.currentTarget.querySelectorAll('button')];
          if (step) { e.preventDefault(); bs[bs.indexOf(e.target as HTMLButtonElement) + step]?.focus(); }
        }}>
          {Array.from({ length: top + 1 }, (_, q) => <button key={q} aria-pressed={q === n} onClick={() => pick(q)}>{q}</button>)}
        </span>
      ) : (
        <input className="g-n" type="number" min={0} max={top} aria-label={label} defaultValue={n} onKeyDown={(e) => { if (e.key === 'Enter') close(); }}
          onChange={(e) => onSet(Math.max(0, Math.min(top, Math.trunc(Number(e.target.value)) || 0)))} />
      )}
    </span>
  );
}

/** Phone: one matchup at a time, to read between games. */
function OnePlan({ deckId, lists, branches, sel, setSel, ro, facts, extra, addRow, set, note, open }: ViewProps & { deckId?: string }) {
  const at = Math.max(0, branches.findIndex((b) => b.id === sel));
  const b = branches[at], f = facts(b.opponent);
  const [adding, setAdding] = useState(false);
  useEffect(() => { setAdding(false); }, [b.id]);
  const turn = (to: number) => { setSel(branches[to].id); document.querySelector('.guide')?.scrollIntoView({ block: 'start' }); };
  const list = (title: string, zone: Zone, pool: Entry[]) => {
    const rows = rowsOf(pool, [b], zone, (e) => qtyIn(b[zone], e.name) > 0 || (zone === 'ins' ? adding : extra.includes(e.name)));
    const rest = pool.filter((e) => !rows.some((r) => cardKey(r.name) === cardKey(e.name)));
    return (
      <section>
        <h3>{title} {count(b[zone]) || ''}</h3>
        {rows.map((e) => <div key={e.name} className="g-line"><Count big zone={zone} n={qtyIn(b[zone], e.name)} max={e.qty} label={e.name} ro={ro} onSet={(q) => set(b, zone, e.name, q)} /><span>{e.name}</span></div>)}
        {!rows.length && ro && <div className="g-line muted">Nothing</div>}
        {!ro && rest.length > 0 && <div className="g-line">{zone === 'outs' ? <AddCard cards={rest} onAdd={addRow} /> : <button className="g-add" onClick={() => setAdding(true)}>Show the whole sideboard</button>}</div>}
      </section>
    );
  };
  return (
    <div className="g-one">
      <div>
        <label className="g-title"><span aria-hidden="true">{oppName(b)}<svg width="13" height="8" viewBox="0 0 10 6" aria-hidden="true"><path d="M1 1l4 4 4-4" stroke="currentColor" strokeWidth="1.4" fill="none" /></svg></span>
          <select aria-label="Matchup" value={b.id} onChange={(e) => setSel(e.target.value)}>{branches.map((x) => <option key={x.id} value={x.id}>{branchLabel(x)}</option>)}</select></label>
        <div className="small muted bar" style={{ gap: '2px 12px' }}><span className="g-facts">{[oppWhen(b), f?.outside !== undefined && `outside ${p100(f.outside)}%`, f?.ours && `ours ${f.ours}`].filter(Boolean).join(', ')}</span>{!ro && <button className="link small" onClick={() => open(b.id)}>Edit matchup</button>}</div>
      </div>
      {(!ro || b.note) && <Note b={b} ro={ro} onChange={(t) => note(b, t)} />}
      {list('Take out', 'outs', lists.main)}
      {list('Bring in', 'ins', lists.side)}
      {branches.length > 1 && (
        <div className="g-turn">
          {at > 0 ? <button className="btn" onClick={() => turn(at - 1)}>‹ {oppName(branches[at - 1])}</button> : <span />}
          {at < branches.length - 1 ? <button className="btn" onClick={() => turn(at + 1)}>{oppName(branches[at + 1])} ›</button> : <span />}
        </div>
      )}
      <ComingFrom key={b.id} lists={lists} branches={branches} b={b} />
      {deckId && b.opponent.trim() && <GuideHands deckId={deckId} branch={b} lists={lists} />}
    </div>
  );
}

/** The swaps to make this plan's deck when the last game was already played with another plan. */
function ComingFrom({ lists, branches, b }: { lists: DeckLists; branches: GuideBranch[]; b: GuideBranch }) {
  const [from, setFrom] = useState('');
  const others = branches.filter((x) => x.id !== b.id);
  if (!others.length) return null;
  const t = transition(lists, others.find((x) => x.id === from) ?? null, b);
  return (
    <div className="g-from">
      <label className="muted">Switching from <select className="select" value={from} onChange={(e) => setFrom(e.target.value)}>
        <option value="">game 1</option>
        {others.map((x) => <option key={x.id} value={x.id}>{branchLabel(x)}</option>)}
      </select></label>
      {from && <span>{swapText(t.ins, t.outs)}</span>}
    </div>
  );
}
