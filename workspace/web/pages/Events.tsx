import { useMemo, useRef, useState, type ClipboardEvent } from 'react';
import { api } from '../api.ts';
import { useMe } from '../auth.tsx';
import {
  addDays, daysBetween, ENTRY_LABEL, eventVariant, EVENT_KINDS, KIND_LABEL, testingWindow,
  type EventDraft, type EventKind, type EventPlan, type EventResult, type Going, type Qualification, type TourEvent,
} from '../../shared/events.ts';
import { Explainer, fmtDate, go, Hint, Modal, pct, Term, today, useApi, useHint, useToast } from '../ui.tsx';
import { FORMAT_LOOK } from '../formatLook.tsx';
import { EventDay, QuickAdd, TodayCard } from './EventDay.tsx';
import type { DeckSummary, Match, VersionRef } from '../types.ts';
import { matchResult } from '../../shared/analytics.ts';
import { played, winRate } from '../../shared/stats.ts';

const FORMAT_NAMES: Record<string, string> = { standard: 'Standard', pioneer: 'Pioneer', modern: 'Modern', limited: 'Limited', other: 'Other' };
const formatName = (f: string) => FORMAT_NAMES[f] ?? '';

/** "Jan 22–24", "Jan 30 – Feb 1", "Mar 3". */
function dates(e: Pick<TourEvent, 'start' | 'end'>) {
  if (!e.end || e.end === e.start) return fmtDate(e.start);
  if (e.start.slice(0, 7) === e.end.slice(0, 7)) return `${fmtDate(e.start)}–${Number(e.end.slice(8))}`;
  return `${fmtDate(e.start)} – ${fmtDate(e.end)}`;
}
const monthName = (iso: string) => new Date(iso + 'T12:00:00').toLocaleDateString(undefined, { month: 'long', year: 'numeric' });

export function EventsPage({ id, sub }: { id?: string; sub?: string }) {
  if (id && sub === 'day') return <EventDay key={id} id={id} />;
  return id ? <EventView key={id} id={id} /> : <EventList />;
}

// ---------------------------------------------------------------- list

function EventList() {
  const me = useMe();
  const [past, setPast] = useState(false);
  const events = useApi<TourEvent[]>(`/events${past ? '?past=1' : ''}`);
  const quals = useApi<Qualification[]>('/qualifications');
  const [kinds, setKinds] = useState<EventKind[]>([]);
  const [format, setFormat] = useState('');
  const [mine, setMine] = useState(false);
  const [adding, setAdding] = useState(false);
  const [here, setHere] = useState(false);
  const [limits, setLimits] = useState(false);
  const shown = (events.data ?? []).filter((e) =>
    (!kinds.length || kinds.includes(e.kind)) && (!format || e.format === format) && (!mine || Object.keys(e.people).length > 0));
  const months: [string, TourEvent[]][] = [];
  for (const e of shown) {
    const m = e.start.slice(0, 7);
    if (months.at(-1)?.[0] !== m) months.push([m, []]);
    months.at(-1)![1].push(e);
  }
  const toggleKind = (k: EventKind) => setKinds((ks) => (ks.includes(k) ? ks.filter((x) => x !== k) : [...ks, k]));
  const mark = async (e: TourEvent, status: Going | null) => {
    const next = await api<TourEvent>(`/events/${e.id}/going`, { method: 'PUT', body: { status } });
    events.setData((list) => list?.map((x) => (x.id === e.id ? next : x)));
  };
  const start = async (e: TourEvent) => {
    if (me?.name && e.people[me.name] !== 'going') await mark(e, 'going');
    go('events', e.id, 'day');
  };
  return (
    <>
      <div className="bar">
        <h1>Events</h1>
        <div className="grow" />
        {me?.admin && <button className="btn ghost small" onClick={() => setLimits(true)}>Reading limits</button>}
        <button className="btn" onClick={() => setHere(true)}>Add the event I'm at</button>
        <button className="btn primary" onClick={() => setAdding(true)}>Add event</button>
      </div>
      {!past && events.data && <TodayCard events={events.data} me={me?.name} onStart={start} />}
      <div className="bar" style={{ gap: 8 }}>
        {EVENT_KINDS.map((k) => <button key={k} className={`btn small ${kinds.includes(k) ? 'seg-on' : ''}`} aria-pressed={kinds.includes(k)} onClick={() => toggleKind(k)}>{KIND_LABEL[k]}</button>)}
        <select className="select" style={{ height: 32, fontSize: 13 }} value={format} onChange={(e) => setFormat(e.target.value)} aria-label="Format">
          <option value="">All formats</option>
          {Object.entries(FORMAT_NAMES).map(([k, v]) => <option key={k} value={k}>{v}</option>)}
        </select>
        <button className={`btn small ${mine ? 'seg-on' : ''}`} aria-pressed={mine} onClick={() => setMine(!mine)}>Someone's going</button>
        <div className="grow" />
        <button className="link small" onClick={() => setPast(!past)}>{past ? 'Upcoming events' : 'Past events'}</button>
      </div>
      <div className="row">
        <div className="col" style={{ flex: '999 1 560px', gap: 20, maxWidth: 900 }}>
          {events.error && <div className="bad">{events.error}</div>}
          {events.data && !shown.length && (
            events.data.length
              ? <div className="muted">Nothing matches these filters.</div>
              : <Explainer title={past ? 'No past events yet.' : 'Upcoming tournaments, in one list.'}>The big North American events are already here. Add an RCQ, a store event or an online qualifier by pasting its link or a screenshot, then mark whether you're going.</Explainer>
          )}
          {months.map(([m, list]) => (
            <section key={m} className="col" style={{ gap: 6 }}>
              <div className="small muted" style={{ padding: '0 4px' }}>{monthName(m + '-01')}</div>
              <div className="card" style={{ padding: '4px 20px' }}>
                {list.map((e) => <EventRow key={e.id} e={e} me={me?.name} onMark={(s) => mark(e, s)} />)}
              </div>
            </section>
          ))}
        </div>
        <Qualified quals={quals.data ?? []} events={events.data ?? []} onChange={quals.reload} />
      </div>
      {adding && <AddEvent onClose={() => setAdding(false)} onSaved={(e) => { setAdding(false); events.reload(); go('events', e.id); }} />}
      {here && <QuickAdd onClose={() => setHere(false)} onPaste={() => { setHere(false); setAdding(true); }} />}
      {limits && <ReadingLimits onClose={() => setLimits(false)} />}
    </>
  );
}

export const FORMAT_COLOR: Record<string, string> = { ...Object.fromEntries(Object.entries(FORMAT_LOOK).map(([k, v]) => [k, v.color])), other: '#8D998E' };

/** "St. Louis, MO" from "America's Center, St. Louis, MO"; "Online" for Arena and MTGO. */
function city(e: TourEvent) {
  if (e.kind === 'arena' || e.kind === 'mtgo') return KIND_LABEL[e.kind];
  const parts = e.place.split(',').map((x) => x.trim()).filter(Boolean);
  return parts.length > 2 ? parts.slice(-2).join(', ') : parts.join(', ');
}

function FormatTag({ f, blank = '—' }: { f: string; blank?: string }) {
  if (!f) return blank ? <span className="ev-fmt muted">{blank}</span> : null;
  return <span className="ev-fmt"><i style={{ background: FORMAT_COLOR[f] ?? FORMAT_COLOR.other }} />{formatName(f)}</span>;
}

const initials = (n: string) => n.split(/\s+/).map((w) => w[0]).join('').slice(0, 2).toUpperCase();
/** Stacked initials, maybes faded; names on hover. */
function Faces({ people, max = 4 }: { people: Record<string, Going>; max?: number }) {
  const list = Object.entries(people).sort((a, b) => (a[1] === b[1] ? a[0].localeCompare(b[0]) : a[1] === 'going' ? -1 : 1));
  const going = list.filter(([, s]) => s === 'going').map(([n]) => n);
  const maybe = list.filter(([, s]) => s === 'maybe').map(([n]) => n);
  const tip = [going.length ? `Going: ${going.join(', ')}` : '', maybe.length ? `Maybe: ${maybe.join(', ')}` : ''].filter(Boolean).join(' · ');
  const { props } = useHint(tip || undefined);
  if (!list.length) return <span className="ev-faces" />;
  return (
    <span className="ev-faces" {...props} tabIndex={0} aria-label={tip}>
      {list.slice(0, max).map(([n, s]) => <b key={n} className={s === 'maybe' ? 'maybe' : ''}>{initials(n)}</b>)}
      {list.length > max && <em>+{list.length - max}</em>}
    </span>
  );
}

/** One button: shows your plan, opens a small menu to change it. */
function MyPlan({ mine, onMark }: { mine?: Going; onMark: (s: Going | null) => void }) {
  const [open, setOpen] = useState(false);
  const pick = (s: Going | null) => { setOpen(false); if (s !== (mine ?? null)) onMark(s); };
  return (
    <span className="ev-plan" onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setOpen(false); }}>
      <button className={`btn small ${mine ? 'seg-on' : ''}`} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        {mine === 'going' ? 'Going' : mine === 'maybe' ? 'Maybe' : 'Going?'}
      </button>
      {open && (
        <span className="ev-menu" role="menu">
          <button role="menuitem" onClick={() => pick('going')}>Going</button>
          <button role="menuitem" onClick={() => pick('maybe')}>Maybe</button>
          {mine && <button role="menuitem" onClick={() => pick(null)}>Not going</button>}
        </span>
      )}
    </span>
  );
}

type RowProps = { e: TourEvent; me?: string; onMark: (s: Going | null) => void };

/** Date, event, city, format, people, your plan: each in its own column. */
function EventRow({ e, me, onMark }: RowProps) {
  return (
    <div className="ev-a">
      <div className="ev-date">{dates(e)}</div>
      <div className="ev-a-name"><a href={`#/events/${e.id}`} className="ev-name">{e.name}</a>{e.target && <span className="ev-target">Testing</span>}<div className="ev-a-sub">{[formatName(e.format), city(e)].filter(Boolean).join(' · ')}</div></div>
      <div className="ev-a-city">{city(e)}</div>
      <FormatTag f={e.format} />
      <Faces people={e.people} />
      {me ? <MyPlan mine={e.people[me]} onMark={onMark} /> : <span />}
    </div>
  );
}

// ---------------------------------------------------------------- qualified

function Qualified({ quals, events, onChange }: { quals: Qualification[]; events: TourEvent[]; onChange: () => void }) {
  const me = useMe();
  const [adding, setAdding] = useState(false);
  const groups = new Map<string, Qualification[]>();
  for (const q of quals) groups.set(q.what, [...(groups.get(q.what) ?? []), q]);
  const remove = async (q: Qualification) => { await api(`/qualifications/${q.id}`, { method: 'DELETE' }); onChange(); };
  return (
    <aside className="card col" style={{ flex: '1 1 260px', maxWidth: 340, gap: 14, padding: '20px 22px' }}>
      <div className="bar"><h3 style={{ fontSize: 15 }}>Qualified</h3><div className="grow" /><button className="btn ghost small" onClick={() => setAdding(true)}>Add</button></div>
      {!quals.length && <div className="small muted">Who has an invite or a seat already. Add yours when you win one.</div>}
      {[...groups].map(([what, qs]) => (
        <div key={what} className="col" style={{ gap: 4 }}>
          <div className="small muted">{what}</div>
          {qs.map((q) => (
            <div key={q.id} className="bar small" style={{ gap: 8 }}>
              <span>{q.player}</span>{q.how && <span className="muted">{q.how}</span>}<div className="grow" />
              {(me?.admin || me?.name === q.player) && <button className="link small" style={{ color: 'var(--muted)' }} onClick={() => remove(q)} aria-label={`Remove ${q.player}`}>Remove</button>}
            </div>
          ))}
        </div>
      ))}
      {adding && <AddQualification events={events} onClose={() => setAdding(false)} onSaved={() => { setAdding(false); onChange(); }} />}
    </aside>
  );
}

function AddQualification({ events, onClose, onSaved }: { events: TourEvent[]; onClose: () => void; onSaved: () => void }) {
  const me = useMe();
  const [f, setF] = useState({ player: me?.name ?? '', what: '', how: '', eventId: '' });
  const [err, setErr] = useState('');
  const invites = events.filter((e) => e.entry !== 'open');
  const save = async () => {
    setErr('');
    try { await api('/qualifications', { body: { player: f.player, what: f.what, how: f.how, eventIds: f.eventId ? [f.eventId] : [] } }); onSaved(); } catch (e: any) { setErr(e.message); }
  };
  return (
    <Modal title="Add a qualification" onClose={onClose}>
      <div className="bar">
        <label className="field" style={{ width: 160 }}>Player<input className="input" value={f.player} onChange={(e) => setF({ ...f, player: e.target.value })} /></label>
        <label className="field grow">Qualified for<input className="input" value={f.what} placeholder="Regional Championship, Standard" onChange={(e) => setF({ ...f, what: e.target.value })} autoFocus /></label>
      </div>
      <div className="bar">
        <label className="field grow">How<input className="input" value={f.how} placeholder="RCQ win, Nov 8" onChange={(e) => setF({ ...f, how: e.target.value })} /></label>
        <label className="field grow">Gets them into<select className="select" value={f.eventId} onChange={(e) => setF({ ...f, eventId: e.target.value })}><option value="">No event yet</option>{invites.map((e) => <option key={e.id} value={e.id}>{e.name} · {dates(e)}</option>)}</select></label>
      </div>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={!f.player.trim() || !f.what.trim()} onClick={save}>Save</button></div>
    </Modal>
  );
}

// ---------------------------------------------------------------- add / edit

interface ReadingInfo { available: boolean; on: boolean; left: number; capReached: boolean; model?: string; settings?: { on: boolean; monthlyCap: number; perPersonDaily: number }; month?: { spent: number; reads: number; byPlayer: Record<string, number> } }
interface Similar { id: string; name: string; start: string; place: string; addedBy?: string }
type Form = { name: string; start: string; end: string; time: string; kind: EventKind; format: string; place: string; entry: TourEvent['entry']; link: string; notes: string };
const EMPTY: Form = { name: '', start: '', end: '', time: '', kind: 'local', format: '', place: '', entry: 'open', link: '', notes: '' };

/** Shrink a screenshot to what the model reads anyway (1568px on the long side). */
export async function shrink(file: Blob): Promise<string> {
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise<HTMLImageElement>((ok, no) => { const i = new Image(); i.onload = () => ok(i); i.onerror = () => no(new Error('That file is not an image.')); i.src = url; });
    const k = Math.min(1, 1568 / Math.max(img.width, img.height));
    const c = document.createElement('canvas');
    c.width = Math.round(img.width * k); c.height = Math.round(img.height * k);
    c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height);
    return c.toDataURL('image/png');
  } finally { URL.revokeObjectURL(url); }
}

function AddEvent({ onClose, onSaved }: { onClose: () => void; onSaved: (e: TourEvent) => void }) {
  const reading = useApi<ReadingInfo>('/events-reading');
  const [step, setStep] = useState<'source' | 'form'>('source');
  const [url, setUrl] = useState('');
  const [image, setImage] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const [f, setF] = useState<Form>(EMPTY);
  const [similar, setSimilar] = useState<Similar[]>([]);
  const file = useRef<HTMLInputElement>(null);
  const r = reading.data;
  const canRead = !!r && r.available && r.on && !r.capReached && r.left > 0;
  const takeImage = async (blob: Blob) => { setErr(''); try { setImage(await shrink(blob)); } catch (e: any) { setErr(e.message); } };
  const onPaste = (e: ClipboardEvent) => {
    const item = [...e.clipboardData.items].find((i) => i.type.startsWith('image/'));
    const blob = item?.getAsFile();
    if (blob) { e.preventDefault(); takeImage(blob); }
  };
  const read = async () => {
    setErr(''); setBusy(true);
    try {
      const res = await api<{ draft: EventDraft; similar: Similar[] }>('/events/read', { body: image ? { image, url: url.trim() || undefined } : { url: url.trim() } });
      const d = res.draft;
      setF({ ...EMPTY, ...d, kind: d.kind || 'local', entry: d.entry || 'open', link: d.link || url.trim() });
      setSimilar(res.similar);
      setStep('form');
    } catch (e: any) { setErr(e.message); reading.reload(); } finally { setBusy(false); }
  };
  const save = async (going: boolean) => {
    setErr('');
    try { onSaved(await api<TourEvent>('/events', { body: { ...f, going } })); } catch (e: any) { setErr(e.message); }
  };
  const left = !r ? '' : !r.available ? 'Reading is not set up. Type it in.' : !r.on ? 'Reading is off. Type it in.' : r.capReached ? 'This month’s reading limit is used up.' : `${r.left} read${r.left === 1 ? '' : 's'} left today`;
  return (
    <Modal title="Add event" onClose={onClose}>
      {step === 'source' ? (
        <>
          <div className="col" style={{ gap: 8 }} onPaste={onPaste}>
            <input className="input" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="Paste the event link, or a screenshot" autoFocus aria-label="Event link" onKeyDown={(e) => { if (e.key === 'Enter' && canRead && (url.trim() || image)) read(); }} />
            {image
              ? <div className="bar" style={{ alignItems: 'flex-start' }}><img src={image} alt="Pasted screenshot" style={{ maxWidth: 240, maxHeight: 160, borderRadius: 6, border: '1px solid var(--line)' }} /><button className="link small" onClick={() => setImage('')}>Remove</button></div>
              : <div className="small muted">Or <button className="link small" onClick={() => file.current?.click()}>choose a screenshot</button>.</div>}
            <input ref={file} type="file" accept="image/png,image/jpeg,image/gif,image/webp" hidden onChange={(e) => { const x = e.target.files?.[0]; if (x) takeImage(x); e.target.value = ''; }} />
          </div>
          {err && <div className="bad">{err}</div>}
          <div className="bar">
            <span className="small muted">{left}</span>
            <div className="grow" />
            <button className="btn ghost" onClick={() => { setF({ ...EMPTY, link: /^https?:\/\//i.test(url.trim()) ? url.trim() : '' }); setStep('form'); }}>Type it in</button>
            <button className="btn primary" disabled={!canRead || busy || !(url.trim() || image)} onClick={read}>{busy ? 'Reading…' : 'Read'}</button>
          </div>
        </>
      ) : (
        <>
          {similar.length > 0 && (
            <div className="warn small">Might already be here: {similar.map((s, i) => <span key={s.id}>{i ? ', ' : ''}<a href={`#/events/${s.id}`} onClick={onClose}>{s.name}</a> ({fmtDate(s.start)})</span>)}</div>
          )}
          <EventFields f={f} set={(p) => setF({ ...f, ...p })} />
          {err && <div className="bad">{err}</div>}
          <div className="bar">
            {url || image ? <button className="link small" onClick={() => setStep('source')}>Back</button> : null}
            <div className="grow" />
            <button className="btn" disabled={!f.name.trim() || !f.start} onClick={() => save(false)}>Save</button>
            <button className="btn primary" disabled={!f.name.trim() || !f.start} onClick={() => save(true)}>Save, I'm going</button>
          </div>
        </>
      )}
    </Modal>
  );
}

function EventFields({ f, set }: { f: Form; set: (p: Partial<Form>) => void }) {
  return (
    <>
      <label className="field">Name<input className="input" value={f.name} onChange={(e) => set({ name: e.target.value })} /></label>
      <div className="bar">
        <label className="field">First day<input className="input" type="date" value={f.start} onChange={(e) => set({ start: e.target.value })} /></label>
        <label className="field">Last day<input className="input" type="date" value={f.end} min={f.start} onChange={(e) => set({ end: e.target.value })} /></label>
        <label className="field" style={{ width: 120 }}>Start time<input className="input" value={f.time} placeholder="11:00 AM" onChange={(e) => set({ time: e.target.value })} /></label>
      </div>
      <div className="bar">
        <label className="field">Kind<select className="select" value={f.kind} onChange={(e) => set({ kind: e.target.value as EventKind })}>{EVENT_KINDS.map((k) => <option key={k} value={k}>{KIND_LABEL[k]}</option>)}</select></label>
        <label className="field">Format<select className="select" value={f.format} onChange={(e) => set({ format: e.target.value })}><option value="">Not known</option>{Object.entries(FORMAT_NAMES).map(([k, v]) => <option key={k} value={k}>{v}</option>)}</select></label>
        <label className="field grow">Entry<select className="select" value={f.entry} onChange={(e) => set({ entry: e.target.value as Form['entry'] })}>{Object.entries(ENTRY_LABEL).map(([k, v]) => <option key={k} value={k}>{v}</option>)}</select></label>
      </div>
      <label className="field">Place<input className="input" value={f.place} placeholder={f.kind === 'arena' || f.kind === 'mtgo' ? 'Online' : 'Store or venue, city'} onChange={(e) => set({ place: e.target.value })} /></label>
      <label className="field">Link<input className="input" value={f.link} onChange={(e) => set({ link: e.target.value })} /></label>
      <label className="field">Notes<input className="input" value={f.notes} placeholder="Regional Championship qualifier, $40" onChange={(e) => set({ notes: e.target.value })} /></label>
    </>
  );
}

function ReadingLimits({ onClose }: { onClose: () => void }) {
  const { data, reload } = useApi<ReadingInfo>('/events-reading');
  const toast = useToast();
  const [f, setF] = useState<{ on: boolean; monthlyCap: string; perPersonDaily: string } | null>(null);
  const s = data?.settings;
  const v = f ?? (s ? { on: s.on, monthlyCap: String(s.monthlyCap), perPersonDaily: String(s.perPersonDaily) } : null);
  const [err, setErr] = useState('');
  const save = async () => {
    if (!v) return;
    setErr('');
    try { await api('/admin/events-reading', { method: 'PUT', body: { on: v.on, monthlyCap: Number(v.monthlyCap), perPersonDaily: Number(v.perPersonDaily) } }); toast('Saved'); setF(null); reload(); } catch (e: any) { setErr(e.message); }
  };
  return (
    <Modal title="Reading links and screenshots" onClose={onClose}>
      {!data ? null : !data.available ? <div className="muted">Off: ANTHROPIC_API_KEY is not set on the workspace service.</div> : v && (
        <>
          <label className="bar" style={{ gap: 8 }}><input type="checkbox" checked={v.on} onChange={(e) => setF({ ...v, on: e.target.checked })} />On</label>
          <div className="bar">
            <label className="field">Monthly limit ($)<input className="input" type="number" min={0} step={1} value={v.monthlyCap} onChange={(e) => setF({ ...v, monthlyCap: e.target.value })} style={{ width: 120 }} /></label>
            <label className="field">Reads per person per day<input className="input" type="number" min={0} step={1} value={v.perPersonDaily} onChange={(e) => setF({ ...v, perPersonDaily: e.target.value })} style={{ width: 120 }} /></label>
          </div>
          {data.month && (
            <div className="small muted">
              This month: ${data.month.spent.toFixed(2)} of ${s?.monthlyCap.toFixed(2)}, {data.month.reads} read{data.month.reads === 1 ? '' : 's'}
              {Object.keys(data.month.byPlayer).length > 0 && <> ({Object.entries(data.month.byPlayer).map(([p, n]) => `${p} ${n}`).join(', ')})</>}. Model {data.model}.
            </div>
          )}
          {err && <div className="bad">{err}</div>}
          <div className="bar"><div className="grow" /><button className="btn primary" disabled={!f} onClick={save}>Save</button></div>
        </>
      )}
    </Modal>
  );
}

// ---------------------------------------------------------------- event page

interface ListRow { key: string; pilot: string; deck: string; deckId?: string; variant?: string; versionId?: string; version: string; final?: { id: string; lineage: string; versionId: string; version: string; current: boolean; guide: boolean } }
interface EventDetail { event: TourEvent; plan: EventPlan | null; lists: ListRow[]; questions: { id: string; title: string; score: number; forEvent: boolean }[]; qualified: string[]; session: string | null }
type Tab = 'plan' | 'lists' | 'results';

function EventView({ id }: { id: string }) {
  const me = useMe();
  const { data, error, reload } = useApi<EventDetail>(`/events/${id}`);
  const [tab, setTab] = useState<Tab | null>(null);
  const [editing, setEditing] = useState(false);
  if (error) return <div className="card bad">{error}</div>;
  if (!data) return null;
  const e = data.event;
  const upcoming = e.end >= new Date().toLocaleDateString('en-CA');
  const t: Tab = tab ?? (upcoming ? 'plan' : 'results');
  const mine = me?.name ? e.people[me.name] : undefined;
  const mark = async (status: Going | null) => { await api(`/events/${e.id}/going`, { method: 'PUT', body: { status } }); reload(); };
  const canDelete = !!me?.admin || (!!e.addedBy && e.addedBy === me?.name);
  const remove = async () => { if (!window.confirm(`Delete ${e.name}?`)) return; await api(`/events/${e.id}`, { method: 'DELETE' }); go('events'); };
  return (
    <>
      <div className="col" style={{ gap: 6 }}>
        <div className="small"><a href="#/events">Events</a></div>
        <div className="bar">
          <h1>{e.name}</h1>
          <div className="grow" />
          <Faces people={e.people} max={8} />
          {me?.name && <MyPlan mine={mine} onMark={mark} />}
          {e.start <= today() && (data.session || e.end >= addDays(today(), -3)) && <a className="btn small primary" style={{ display: 'inline-flex', alignItems: 'center', textDecoration: 'none' }} href={`#/events/${e.id}/day`}>Log rounds</a>}
          <button className="btn small" onClick={() => setEditing(true)}>Edit</button>
        </div>
        <div className="muted">
          {[dates(e) + (e.time ? `, ${e.time}` : ''), e.place, formatName(e.format), KIND_LABEL[e.kind], e.entry !== 'open' ? ENTRY_LABEL[e.entry] : ''].filter(Boolean).join(' · ')}
          {e.link && <> · <a href={e.link} target="_blank" rel="noreferrer noopener">Event page</a></>}
        </div>
        {e.notes && <div>{e.notes}</div>}
        {data.qualified.length > 0 && <div className="small muted">Qualified: {data.qualified.join(', ')}</div>}
      </div>
      <div className="bar" style={{ gap: 4 }} role="tablist">
        {(['plan', 'lists', 'results'] as const).map((k) => (
          <button key={k} role="tab" aria-selected={t === k} className={`btn small ${t === k ? 'seg-on' : 'ghost'}`} onClick={() => setTab(k)}>
            {k === 'plan' ? 'Plan' : k === 'lists' ? `Lists${data.lists.length ? ` ${data.lists.length}` : ''}` : 'Results'}
          </button>
        ))}
      </div>
      {t === 'plan' && <PlanTab d={data} onEdit={() => setEditing(true)} />}
      {t === 'lists' && <ListsTab d={data} onChange={reload} />}
      {t === 'results' && <ResultsTab e={e} session={data.session} onSaved={reload} />}
      {editing && <EditEvent e={e} canDelete={canDelete} onDelete={remove} onClose={() => setEditing(false)} onSaved={() => { setEditing(false); reload(); }} />}
    </>
  );
}

function PlanTab({ d, onEdit }: { d: EventDetail; onEdit: () => void }) {
  const e = d.event;
  const plan = d.plan;
  if (!plan) return <div className="card muted" style={{ maxWidth: 900 }}>Set the format to see which decks the team tested for this event. <button className="link" onClick={onEdit}>Edit</button></div>;
  const { from, to } = plan.window;
  const total = daysBetween(from, to) + 1;
  const at = (day: string) => (daysBetween(from, day) / total) * 100;
  const todayIso = new Date().toLocaleDateString('en-CA');
  const todayPct = todayIso >= from && todayIso <= to ? at(todayIso) : null;
  const wins = (r: EventPlan['rows'][number]) => {
    const rec = { w: r.wins, l: r.losses, d: r.draws };
    return played(rec) ? pct(winRate(rec)) : '';
  };
  return (
    <div className="col" style={{ gap: 20, maxWidth: 900 }}>
      <div className="card col" style={{ gap: 14 }}>
        <div className="bar">
          <span><Term tip="Which decks were focus decks on each day. Games count from matches in this format, by session date.">Testing</Term> {fmtDate(from)} – {fmtDate(to)}</span>
          {e.listsDue && <span className="muted">Lists due {fmtDate(e.listsDue)}</span>}
          <div className="grow" />
          <a className="small" href={`#/sessions/event/${e.id}`}>{plan.games} game{plan.games === 1 ? '' : 's'}, {plan.players} player{plan.players === 1 ? '' : 's'}</a>
        </div>
        {!plan.rows.length && <div className="muted">No focus decks in this window yet. Mark decks as focus on the Decks page.</div>}
        {plan.rows.length > 0 && (
          <div className="col" style={{ gap: 6 }}>
            <div className="ev-axis"><span>{fmtDate(from)}</span><span>{fmtDate(addDays(from, Math.floor(total / 2)))}</span><span>{fmtDate(to)}</span></div>
            {plan.rows.map((r) => (
              <div key={r.deckId} className="ev-plan-row">
                <a href={`#/decks/${r.deckId}`} className="ev-plan-name">{r.name}</a>
                <div className="ev-track" aria-label={`${r.name} focus ${r.spans.map(([a, b]) => `${fmtDate(a)} to ${fmtDate(b)}`).join(', ') || 'from now'}`}>
                  {r.spans.map(([a, b]) => <i key={a} style={{ left: `${at(a)}%`, width: `${at(addDays(b, 1)) - at(a)}%` }} />)}
                  {r.now && todayPct !== null && <i className="ahead" style={{ left: `${todayPct}%`, width: `${100 - todayPct}%` }} />}
                  {todayPct !== null && <b style={{ left: `${todayPct}%` }} />}
                </div>
                <span className="ev-plan-num">{r.games ? `${r.games} g` : ''}</span>
                <span className="ev-plan-num">{wins(r)}</span>
              </div>
            ))}
          </div>
        )}
        {plan.changes.length > 0 && (
          <div className="col small" style={{ gap: 2 }}>
            {plan.changes.slice(-6).reverse().map((c, i) => <div key={i} className="muted">{fmtDate(c.at)}: {c.deck} {c.focus ? 'made a focus deck' : 'no longer a focus deck'}{c.by ? ` (${c.by})` : ''}</div>)}
          </div>
        )}
      </div>
      {d.questions.length > 0 && (
        <div className="card col" style={{ gap: 8 }}>
          <div className="bar"><h3 style={{ fontSize: 15 }}>{d.questions.some((q) => q.forEvent) ? 'Questions for this event' : 'Open questions'}</h3><div className="grow" /><a className="small" href="#/questions">All questions</a></div>
          {d.questions.map((q) => <div key={q.id} className={q.forEvent || !d.questions.some((x) => x.forEvent) ? '' : 'muted'}>{q.title}</div>)}
        </div>
      )}
    </div>
  );
}

function ListsTab({ d, onChange }: { d: EventDetail; onChange: () => void }) {
  const me = useMe();
  const toast = useToast();
  const guides = useApi<{ id: string; deckVersionId: string; frozen: boolean; updatedAt: string }[]>('/guides');
  const [starting, setStarting] = useState(false);
  const e = d.event;
  const mark = async (l: ListRow) => {
    // A final holds the list and, when the version has one, its newest locked sideboard guide.
    const guide = (guides.data ?? []).filter((g) => g.deckVersionId === l.versionId && g.frozen).sort((x, y) => y.updatedAt.localeCompare(x.updatedAt))[0];
    try {
      await api('/packets', { body: { event: e.name, date: e.start, pilot: l.pilot, deckVersionId: l.versionId, guideId: guide?.id, lineage: l.final?.lineage, eventId: e.id } });
      toast(`${l.version} is final`); onChange();
    } catch (x: any) { toast(x.message); }
  };
  return (
    <div className="col" style={{ gap: 12, maxWidth: 900 }}>
      {d.lists.length ? (
        <div className="card scroll" style={{ padding: '8px 20px' }}>
          <table className="t">
            <thead><tr><th style={{ width: '14%' }}>Pilot</th><th>List</th><th style={{ width: '30%' }}>Final</th></tr></thead>
            <tbody>{d.lists.map((l) => (
              <tr key={l.key}>
                <td>{l.pilot}</td>
                <td>{l.deckId ? <a href={`#/decks/${l.deckId}`}>{l.deck}</a> : l.deck} <span className="muted">{l.version}</span></td>
                <td>
                  {l.final && <a href={`#/packets/${l.final.id}`}>{l.final.current ? 'Final' : `Final is ${l.final.version}`}</a>}
                  {l.final && !l.final.guide && <span className="small muted"> · no guide</span>}
                  {l.versionId && !l.final?.current && <> {l.final && ' · '}<button className="link" onClick={() => mark(l)}>{l.final ? `Mark ${l.version.split(' · ').pop()} final` : 'Mark final'}</button></>}
                </td>
              </tr>
            ))}</tbody>
          </table>
        </div>
      ) : <div className="card muted">No lists for this event yet.</div>}
      {me?.name && <div className="bar"><button className="btn" onClick={() => setStarting(true)}>Start my list</button></div>}
      {starting && <StartList e={e} pilot={me!.name!} onClose={() => setStarting(false)} />}
    </div>
  );
}

/** Start a pilot's list: a new variant of a deck, named for the event and pilot. */
function StartList({ e, pilot, onClose }: { e: TourEvent; pilot: string; onClose: () => void }) {
  const versions = useApi<VersionRef[]>('/versions');
  const inFormat = (versions.data ?? []).filter((v) => v.latest && (!e.format || e.format === 'other' || v.format === e.format))
    .sort((x, y) => Number(y.focus) - Number(x.focus) || x.deckName.localeCompare(y.deckName) || Number(!!x.variant) - Number(!!y.variant));
  const decks = [...new Map(inFormat.map((v) => [v.deckId, v])).values()];
  const [deckId, setDeckId] = useState('');
  const deck = deckId || decks[0]?.deckId || '';
  const lines = inFormat.filter((v) => v.deckId === deck);
  const [from, setFrom] = useState('');
  const start = from && lines.some((v) => v.id === from) ? from : lines[0]?.id ?? '';
  const [err, setErr] = useState('');
  const save = async () => {
    setErr('');
    try { await api(`/events/${e.id}/lists`, { body: { deckVersionId: start } }); onClose(); go('decks', deck); } catch (x: any) { setErr(x.message); }
  };
  return (
    <Modal title={`Start my list for ${e.name}`} onClose={onClose}>
      <div className="bar">
        <label className="field grow">Deck<select className="select" value={deck} onChange={(x) => { setDeckId(x.target.value); setFrom(''); }}>{decks.map((v) => <option key={v.deckId} value={v.deckId}>{v.deckName}{v.focus ? ' (focus)' : ''}</option>)}</select></label>
        <label className="field grow">Start from<select className="select" value={start} onChange={(x) => setFrom(x.target.value)}>{lines.map((v) => <option key={v.id} value={v.id}>{v.variant ?? 'Current'} v{v.number}</option>)}</select></label>
      </div>
      <div className="small muted">Makes a variant called “{eventVariant(e.name, pilot)}” on the deck. Change it like any variant, then mark it final.</div>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={!start} onClick={save}>Start</button></div>
    </Modal>
  );
}

function ResultsTab({ e, session, onSaved }: { e: TourEvent; session: string | null; onSaved: () => void }) {
  const me = useMe();
  const decks = useApi<DeckSummary[]>('/decks');
  const rounds = useApi<Match[]>(session ? `/matches?sessionId=${session}` : null, [session]);
  const deckName = new Map((decks.data ?? []).map((d) => [d.id, d.name]));
  // Rounds logged on event day, by player, in the order they were played.
  const byPlayer = new Map<string, Match[]>();
  for (const m of [...(rounds.data ?? [])].sort((a, b) => a.createdAt.localeCompare(b.createdAt))) if (m.complete && m.aPlayer) byPlayer.set(m.aPlayer, [...(byPlayer.get(m.aPlayer) ?? []), m]);
  const autoRecord = (player: string) => {
    const rs = (byPlayer.get(player) ?? []).map(matchResult);
    return rs.length ? `${rs.filter((r) => r === 'a').length}–${rs.filter((r) => r === 'b').length}${rs.some((r) => r === 'draw') ? `–${rs.filter((r) => r === 'draw').length}` : ''}` : '';
  };
  const toast = useToast();
  // Each row with the saved row it was loaded from (none for a new one), so a save sends only what changed.
  type Row = EventResult & { was: EventResult | null };
  const saved = (rs: EventResult[] = []): Row[] => rs.map((r) => ({ ...r, was: r }));
  const [rows, setRows] = useState<Row[]>(() => e.results?.length ? saved(e.results) : Object.entries(e.people).filter(([, s]) => s === 'going').map(([player]) => ({ player, record: '', finish: '', notes: '', was: null })));
  const [removed, setRemoved] = useState<EventResult[]>([]);
  const [base, setBase] = useState({ takeaways: e.takeaways ?? '', field: e.field ?? '' });
  const [takeaways, setTakeaways] = useState(e.takeaways ?? '');
  const [field, setField] = useState(e.field ?? '');
  const [dirty, setDirty] = useState(false);
  const [err, setErr] = useState('');
  const options = useMemo(() => (decks.data ?? []).filter((d) => !e.format || d.format === e.format).sort((a, b) => a.name.localeCompare(b.name)), [decks.data, e.format]);
  const set = (i: number, p: Partial<EventResult>) => { setRows((rs) => rs.map((r, j) => (j === i ? { ...r, ...p } : r))); setDirty(true); };
  const save = async () => {
    setErr('');
    const resultChanges = [
      ...removed.map((was) => ({ was, now: null })),
      ...rows.flatMap(({ was, ...now }) => (was && JSON.stringify(was) === JSON.stringify(now) ? [] : [{ was, now }])),
    ];
    try {
      const next = await api<TourEvent>(`/events/${e.id}`, { method: 'PATCH', body: { resultChanges, ...(takeaways !== base.takeaways ? { takeaways } : {}), ...(field !== base.field ? { field } : {}) } });
      setRows(saved(next.results)); setRemoved([]);
      setTakeaways(next.takeaways ?? ''); setField(next.field ?? ''); setBase({ takeaways: next.takeaways ?? '', field: next.field ?? '' });
      setDirty(false); toast('Saved'); onSaved();
    } catch (x: any) { setErr(x.message); }
  };
  return (
    <div className="col" style={{ gap: 16, maxWidth: 900 }}>
      <div className="card scroll" style={{ padding: '8px 20px' }}>
        <table className="t ev-results">
          <thead><tr><th style={{ width: '16%' }}>Player</th><th>Deck</th><th style={{ width: '11%' }}>Record</th><th style={{ width: '15%' }}>Finish</th><th>Notes</th><th style={{ width: 36 }} /></tr></thead>
          <tbody>
            {rows.map((r, i) => (
              <tr key={i}>
                <td><input className="input" value={r.player} onChange={(x) => set(i, { player: x.target.value })} aria-label="Player" /></td>
                <td><select className="select" value={r.deckId ?? ''} onChange={(x) => set(i, { deckId: x.target.value || undefined })} aria-label="Deck"><option value="" />{options.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}</select></td>
                <td><input className="input" value={r.record} placeholder={autoRecord(r.player) || '7-2'} onChange={(x) => set(i, { record: x.target.value })} aria-label="Record" /></td>
                <td><input className="input" value={r.finish} placeholder="Day 2" onChange={(x) => set(i, { finish: x.target.value })} aria-label="Finish" /></td>
                <td><input className="input" value={r.notes} onChange={(x) => set(i, { notes: x.target.value })} aria-label="Notes" /></td>
                <td><button className="btn ghost small" aria-label="Remove row" onClick={() => { if (r.was) setRemoved([...removed, r.was]); setRows(rows.filter((_, j) => j !== i)); setDirty(true); }}>×</button></td>
              </tr>
            ))}
          </tbody>
        </table>
        <div className="bar" style={{ padding: '8px 0' }}><button className="link small" onClick={() => { setRows([...rows, { player: rows.some((r) => r.player === me?.name) ? '' : me?.name ?? '', record: '', finish: '', notes: '', was: null }]); setDirty(true); }}>Add a player</button></div>
      </div>
      {byPlayer.size > 0 && (
        <div className="card col" style={{ gap: 10 }}>
          <h3 style={{ fontSize: 15 }}>Rounds</h3>
          {[...byPlayer].map(([player, ms]) => (
            <div key={player} className="col" style={{ gap: 2 }}>
              <b>{player} <span className="muted" style={{ fontWeight: 400 }}>{autoRecord(player)}</span></b>
              {ms.map((m, i) => {
                const r = matchResult(m);
                return <div key={m.id} className="small">{i + 1}. {deckName.get(m.bDeckId ?? '') ?? ''} <span className={r === 'a' ? 'good' : r === 'b' ? 'bad' : 'muted'}>{r === 'a' ? 'won' : r === 'b' ? 'lost' : 'drew'} {m.games.filter((g) => g.winner === 'a').length}–{m.games.filter((g) => g.winner === 'b').length}</span>{m.notes ? <span className="muted"> · {m.notes}</span> : null}</div>;
              })}
            </div>
          ))}
        </div>
      )}
      <label className="field">What we learned<textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={4} value={takeaways} onChange={(x) => { setTakeaways(x.target.value); setDirty(true); }} /></label>
      <label className="field"><span><Term tip="Paste the metagame breakdown or top decks from coverage.">The field</Term></span><textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={4} value={field} onChange={(x) => { setField(x.target.value); setDirty(true); }} /></label>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={!dirty} onClick={save}>Save</button></div>
    </div>
  );
}

function EditEvent({ e, canDelete, onDelete, onClose, onSaved }: { e: TourEvent; canDelete: boolean; onDelete: () => void; onClose: () => void; onSaved: () => void }) {
  const [f, setF] = useState<Form>({ name: e.name, start: e.start, end: e.end, time: e.time ?? '', kind: e.kind, format: e.format, place: e.place, entry: e.entry, link: e.link ?? '', notes: e.notes });
  const [plan, setPlan] = useState({ target: !!e.target, testingFrom: e.testingFrom ?? '', listsDue: e.listsDue ?? '' });
  const [err, setErr] = useState('');
  const save = async () => {
    setErr('');
    try { await api(`/events/${e.id}`, { method: 'PATCH', body: { ...f, ...plan } }); onSaved(); } catch (x: any) { setErr(x.message); }
  };
  const win = testingWindow({ start: f.start || e.start, testingFrom: plan.testingFrom || undefined });
  return (
    <Modal title="Edit event" onClose={onClose}>
      <EventFields f={f} set={(p) => setF({ ...f, ...p })} />
      <div className="bar">
        <Hint tip="Shows the event as one the team is testing for."><label className="bar" style={{ gap: 8 }}><input type="checkbox" checked={plan.target} onChange={(x) => setPlan({ ...plan, target: x.target.checked })} />Testing for it</label></Hint>
        <label className="field"><span><Term tip="Six weeks before the event unless set.">Testing from</Term></span><input className="input" type="date" value={plan.testingFrom || win.from} max={win.to} onChange={(x) => setPlan({ ...plan, testingFrom: x.target.value })} /></label>
        <label className="field">Lists due<input className="input" type="date" value={plan.listsDue} max={f.start} onChange={(x) => setPlan({ ...plan, listsDue: x.target.value })} /></label>
      </div>
      {err && <div className="bad">{err}</div>}
      <div className="bar">
        {canDelete && <button className="btn danger" onClick={onDelete}>Delete</button>}
        <div className="grow" />
        <button className="btn primary" disabled={!f.name.trim() || !f.start} onClick={save}>Save</button>
      </div>
    </Modal>
  );
}
