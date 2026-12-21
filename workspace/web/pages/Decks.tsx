import { Fragment, useEffect, useMemo, useRef, useState } from 'react';
import { api, ApiError } from '../api.ts';
import { exportArena, type DiffLine } from '../../shared/decklist.ts';
import { playableInPhase } from '../../shared/phase.ts';
import { gapLine } from '../../shared/cardGaps.ts';
import { formatName, useFormat } from '../format.tsx';
import { fmtDate, go, Hint, Modal, rec, Term, useApi, useDebounced, useToast } from '../ui.tsx';
import { Decklist, ManaCurve } from '../decklist.tsx';
import { ColorFilter, StatsSummary, StatsTab } from '../stats.tsx';
import { findDeck } from '../deckfilter.ts';
import { ColorPips } from '../colors.tsx';
import { BuildTree, linesOf } from '../builds.tsx';
import { usePlay } from '../play.tsx';
import { GuideEditor } from './Guides.tsx';
import { HandsTab } from '../hands.tsx';
import { ALL_TIP, FOCUS_TIP, META_TIP, SHARE_TIP } from '../terms.ts';

const SORT_KEY = 'cw.decks.sort';
import { useMe } from '../auth.tsx';
import { isFocus } from '../../shared/model.ts';
import type { DeckDetail, DeckSummary, Issue, VersionView } from '../types.ts';

interface DeckEventList { key: string; pilot: string; variant?: string; versionId?: string; version: string; final?: { id: string; current: boolean; version: string } }
interface DeckEvents {
  upcoming: { id: string; name: string; start: string; end: string; target?: boolean; people: Record<string, string>; window: { from: string; to: string }; lists: DeckEventList[]; focusFrom?: string; games: number; record: { w: number; l: number; d: number } }[];
  past: { id: string; name: string; start: string; end: string; results: { player: string; record: string; finish: string }[] }[];
}
const eventDates = (e: { start: string; end: string }) => (e.end && e.end !== e.start ? `${fmtDate(e.start)} – ${fmtDate(e.end)}` : fmtDate(e.start));

/** Events this deck is tested for, with its lists, and past events where someone played it. */
function DeckEventsTab({ d, onPick }: { d: DeckEvents; onPick: (versionId: string) => void }) {
  return (
    <div className="col" style={{ gap: 16 }}>
      {d.upcoming.length > 0 && (
        <table className="t">
          <thead><tr><th>Upcoming</th><th style={{ width: '24%' }}>Testing</th><th>Lists</th></tr></thead>
          <tbody>{d.upcoming.map((e) => (
            <tr key={e.id}>
              <td><a href={`#/events/${e.id}`}>{e.name}</a><div className="small muted">{eventDates(e)}</div></td>
              <td>{e.games ? `${e.games} game${e.games === 1 ? '' : 's'}, ${rec(e.record)}` : <span className="muted">No games yet</span>}</td>
              <td>{e.lists.length ? e.lists.map((l) => (
                <div key={l.key}>{l.pilot} {l.versionId ? <button className="link" onClick={() => onPick(l.versionId!)}>{l.version}</button> : <span className="muted">{l.version}</span>}
                  <span className="small muted">{l.final ? (l.final.current ? ' · final' : ` · final is ${l.final.version}`) : ''}</span></div>
              )) : <span className="muted">None yet</span>}</td>
            </tr>
          ))}</tbody>
        </table>
      )}
      {d.past.length > 0 && (
        <table className="t">
          <thead><tr><th>Played at</th><th style={{ width: '24%' }}>Player</th><th style={{ width: '16%' }}>Record</th><th>Finish</th></tr></thead>
          <tbody>{d.past.flatMap((e) => e.results.map((r, i) => (
            <tr key={e.id + r.player}>
              <td>{i === 0 && <><a href={`#/events/${e.id}`}>{e.name}</a><div className="small muted">{eventDates(e)}</div></>}</td>
              <td>{r.player}</td><td>{r.record}</td><td>{r.finish}</td>
            </tr>
          )))}</tbody>
        </table>
      )}
    </div>
  );
}

export function DecksPage({ id }: { id?: string }) {
  const decks = useApi<DeckSummary[]>('/decks');
  const { format, formats, setFormat } = useFormat();
  // A link to a deck of another format moves the switch to it; moving the switch away from the
  // open deck's format goes back to that format's list.
  const prev = useRef({ format, id });
  useEffect(() => {
    const d = id ? decks.data?.find((x) => x.id === id) : undefined;
    if (!d && id && !decks.data) return;
    const df = d?.format ?? 'standard';
    if (d && df !== format) {
      if (prev.current.id === id && prev.current.format !== format) go('decks');
      else if (formats.includes(df)) setFormat(df);
    }
    prev.current = { format, id };
  }, [id, format, decks.data, formats, setFormat]);
  const [q, setQ] = useState('');
  const [colors, setColors] = useState<string[]>([]);
  const [importing, setImporting] = useState(false);
  const admin = !!useMe()?.admin;
  const refresh = useApi<{ last: { at: string; by?: string } | null; wait: number; source: string | null }>(`/meta-refresh?format=${format}`, [format]);
  const shareTip = refresh.data?.last ? `${SHARE_TIP.slice(0, -1)}, from MTGGoldfish. Updated ${fmtDate(refresh.data.last.at)}.` : SHARE_TIP;
  const live = (decks.data ?? []).filter((d) => !d.archived && (d.format ?? 'standard') === format);
  // Search matches deck names and the cards in each deck; hits says which card matched.
  const hits = new Map<string, string | undefined>();
  for (const d of live) { const m = findDeck(d, q, colors); if (m) hits.set(d.id, m.hit); }
  const list = live.filter((d) => hits.has(d.id));
  const filtering = !!q.trim() || colors.length > 0;
  const byShare = (a: DeckSummary, b: DeckSummary) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0) || a.name.localeCompare(b.name);
  const focus = list.filter(isFocus).sort(byShare);
  const meta = list.filter((d) => !isFocus(d)).sort(byShare);
  // "By share" shows every deck in one list, most played first; Focus decks keep a mark.
  const [byShareOn, setByShareOn] = useState(() => { try { return localStorage.getItem(SORT_KEY) === 'share'; } catch { return false; } });
  const toggleSort = () => setByShareOn((on) => { try { localStorage.setItem(SORT_KEY, on ? 'groups' : 'share'); } catch { /* storage blocked */ } return !on; });
  const all = [...list].sort(byShare);
  // With no deck in the address, open the first one the list shows.
  const selected = id ?? (byShareOn ? all[0] : focus[0] ?? meta[0])?.id;
  const groups = (byShareOn
    ? ([['All decks', ALL_TIP, all]] as const)
    : ([['Focus', FOCUS_TIP, focus], ['Meta', META_TIP, meta]] as const)).filter(([, , ds]) => ds.length);

  return (
    <>
      <div className="bar">
        <h1>Decks</h1>
        <div className="grow" />
        <input className="input" aria-label="Search decks or cards" placeholder="Search decks or cards" value={q} onChange={(e) => setQ(e.target.value)} style={{ width: 240 }} />
        <ColorFilter value={colors} onChange={setColors} />
        {admin && <UpdateShares format={format} wait={refresh.data?.wait ?? 0} last={refresh.data?.last?.at} onDone={() => { refresh.reload(); decks.reload(); }} />}
        <button className="btn primary" onClick={() => setImporting(true)}>Import</button>
      </div>
      {decks.data && !decks.data.some((d) => !d.archived && (d.format ?? 'standard') === format) ? (
        <div className="card empty">No {formats.length > 1 ? `${formatName(format)} ` : ''}decks yet. Import a list from Arena or MTGO.</div>
      ) : (
        <div className={`row decks${id ? ' open' : ''}`}>
          <nav className="list" aria-label="Decks">
            {filtering && (
              <div className="filter-count"><span className="grow">{list.length} of {live.length}</span><button type="button" className="link" onClick={() => { setQ(''); setColors([]); }}>Clear</button></div>
            )}
            {filtering && !list.length && <div className="muted" style={{ padding: '6px 14px' }}>No deck matches.</div>}
            {groups.map(([name, tip, ds], i) => (
              <Fragment key={name}>
                <div className="group" style={{ display: 'flex', justifyContent: 'space-between', ...(i === 0 ? { paddingTop: 0 } : {}) }}>
                  <Term tip={tip}>{name}</Term>
                  {i === 0 && (
                    <Hint tip={byShareOn ? `${shareTip} Click to group by Focus and Meta again.` : `${shareTip} Click to list every deck by share.`}>
                      <button type="button" className="link" aria-pressed={byShareOn} onClick={toggleSort} style={{ color: byShareOn ? 'var(--ink)' : 'inherit', fontWeight: byShareOn ? 600 : 400 }}>Share{byShareOn ? ' ↓' : ''}</button>
                    </Hint>
                  )}
                </div>
                {ds.map((d) => <DeckLink key={d.id} d={d} on={d.id === selected} mark={byShareOn && isFocus(d)} hit={hits.get(d.id)} />)}
              </Fragment>
            ))}
          </nav>
          {selected && <DeckView key={selected} id={selected} onChange={decks.reload} />}
        </div>
      )}
      {importing && <ImportModal format={format} onClose={() => setImporting(false)} onDone={(newId) => { setImporting(false); decks.reload(); go('decks', newId); }} />}
    </>
  );
}

/** Admins only: fetch MTGGoldfish's shares now. Once a day; the weekly run happens on its own. */
function UpdateShares({ format, wait, last, onDone }: { format: string; wait: number; last?: string; onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const run = async () => {
    if (wait > 0) return;
    setBusy(true);
    try {
      const r = await api<{ updated: number; added: string[]; dropped: string[] }>('/admin/meta-refresh', { body: { format } });
      toast([`${r.updated} shares updated`, r.added.length && `added ${r.added.join(', ')}`, r.dropped.length && `${r.dropped.join(', ')} left the meta`].filter(Boolean).join('; ') + '.');
      onDone();
    } catch (e: any) { toast(e.message); } finally { setBusy(false); }
  };
  const tip = wait > 0 ? `Updated ${last ? fmtDate(last) : 'today'}. You can update again in ${Math.ceil(wait / 3_600_000)} h.` : 'Fetch meta shares from MTGGoldfish now and add new archetypes. Also runs weekly.';
  return <Hint tip={tip}><button className="btn ghost" disabled={busy} aria-disabled={wait > 0} style={wait > 0 ? { opacity: 0.5, cursor: 'default' } : undefined} onClick={run}>{busy ? 'Updating…' : 'Update shares'}</button></Hint>;
}

function DeckLink({ d, on, mark, hit }: { d: DeckSummary; on: boolean; mark?: boolean; hit?: string }) {
  return (
    <a href={`#/decks/${d.id}`} className={on ? 'on' : ''} style={{ alignItems: 'center', gap: 10, justifyContent: 'flex-start' }}>
      <span className="pips-col"><ColorPips colors={d.colors} /></span>
      <span className="col grow" style={{ gap: 2 }}>
        <span>{d.name}{mark && <span className="focus-dot" role="img" aria-label="Focus deck" title="Focus deck" />}</span>
        {hit && <span className="hit">{hit}</span>}
        {!!d.latest?.errors && <span className="small bad" style={{ fontWeight: 400 }}>Not legal</span>}
      </span>
      {!!d.fieldShare && <span className="small muted" style={{ fontWeight: 400, fontVariantNumeric: 'tabular-nums' }}>{(d.fieldShare * 100).toFixed(1)}%</span>}
    </a>
  );
}

function DeckView({ id, onChange }: { id: string; onChange: () => void }) {
  const { data, reload, error } = useApi<DeckDetail>(`/decks/${id}`);
  const [sel, setSel] = useState<string | null>(null);
  const [tab, setTab] = useState<'list' | 'stats' | 'guide' | 'hands' | 'events'>('list');
  const evs = useApi<DeckEvents>(`/decks/${id}/events`, [id]);
  const [confirmMain, setConfirmMain] = useState(false);
  const [editing, setEditing] = useState<{ base: VersionView; newVariant: boolean } | null>(null);
  const [exporting, setExporting] = useState(false);
  const play = usePlay();
  const { formats } = useFormat();
  const toast = useToast();
  const game = useApi<{ game?: string | null }>('/meta').data?.game;
  if (error) return <div className="card bad">{error}</div>;
  if (!data) return null;
  if (!data.versions.length) return <NoList data={data} onChange={() => { reload(); onChange(); }} />;
  const focus = isFocus(data.deck);
  const lines = linesOf(data.versions);
  const mainTip = lines[0].versions.at(-1) ?? data.versions.at(-1)!;
  const v = data.versions.find((x) => x.id === sel) ?? mainTip;
  const line = lines.find((l) => (l.variant ?? '') === (v.variant ?? ''))!;
  const tip = line.versions.at(-1)!;
  const parent = data.versions.find((x) => x.id === v.parentId);
  const errors = v.issues.filter((i) => i.level === 'error');
  const r = data.records[v.id];
  const refresh = () => { reload(); onChange(); };
  const makeMain = async () => {
    if (errors.length && !confirmMain) { setConfirmMain(true); return; }
    setConfirmMain(false);
    try { const nv = await api<VersionView>(`/versions/${v.id}/make-main`, { method: 'POST' }); toast(`Current is now v${nv.number}`); setSel(nv.id); refresh(); }
    catch (e: any) { toast(e.message); }
  };
  const pin = async () => {
    try { await api(`/decks/${data.deck.id}`, { method: 'PATCH', body: { focus: !focus } }); refresh(); }
    catch (e: any) { toast(e.message); }
  };
  const playable = !!game && playableInPhase(data.deck, true, formats);
  const finals: Record<string, string> = {};
  for (const f of data.finals ?? []) finals[f.versionId] = `Final for ${f.event} · ${f.pilot}`;
  const vFinals = (data.finals ?? []).filter((f) => f.versionId === v.id);
  // The event this deck is being tested for: the next one the team plans for, while it is a focus deck.
  const up = evs.data?.upcoming ?? [];
  const next = focus ? up.find((e) => e.lists.length) ?? up.find((e) => e.target) ?? up[0] : undefined;
  const pilots = next ? [...new Set(next.lists.map((l) => l.pilot))] : [];

  return (
    <section className="card col" style={{ flex: '999 1 520px', gap: 20 }} aria-label={data.deck.name}>
      <a href="#/decks" className="phone-only small">All decks</a>
      <div className="bar" style={{ gap: 10 }}>
        <h2>{data.deck.name}</h2>
        <ColorPips colors={data.colors} size={15} />
        <div className="grow" />
        <Hint tip={focus ? 'A focus deck. Turn it off when the team moves on.' : 'Make it a focus deck: top of the list, and a row on Matchups.'}>
          <button className={`btn small ${focus ? 'seg-on' : ''}`} onClick={pin} aria-pressed={focus}>Focus</button>
        </Hint>
        {playable && <button className="btn small primary" onClick={() => play({ deckId: data.deck.id, versionId: tip.id })}>Play</button>}
        <button className="btn small" onClick={() => setExporting(true)}>Export</button>
        <button className="btn small" onClick={() => setEditing({ base: tip, newVariant: false })}>Edit</button>
        <Hint tip="A named alternate build, kept beside the main list."><button className="btn small" onClick={() => setEditing({ base: v, newVariant: true })}>New variant</button></Hint>
      </div>

      {data.versions.length > 1 && (
        <div className="builds">
          <BuildTree versions={data.versions} selected={v.id} onSelect={(id) => { setSel(id); setConfirmMain(false); }} records={data.records} finals={finals} />
          <div className="col" style={{ flex: '1 1 240px', gap: 6, minWidth: 0 }}>
            <div className="bar" style={{ gap: 8, alignItems: 'baseline' }}>
              <strong>v{v.number} · {line.name}</strong>
              <span className="small muted">{[v.createdBy, fmtDate(v.createdAt), r && rec(r)].filter(Boolean).join(' · ')}</span>
            </div>
            <div className="small muted">{parent ? `Changes from v${parent.number}` : 'First version'}</div>
            {v.diff.length > 0 && <DiffLines diff={v.diff} />}
            {v.notes && <div className="small muted deck-notes">{v.notes}</div>}
            {vFinals.map((f) => <div key={f.id} className="small">Final for {f.eventId ? <a href={`#/events/${f.eventId}`}>{f.event}</a> : f.event} · {f.pilot} · <a href={`#/packets/${f.id}`}>Print</a></div>)}
            {v.variant && v.id === tip.id && (
              <div className="bar" style={{ gap: 10 }}>
                <Hint tip="Make this variant the deck's default list."><button className="btn small" onClick={makeMain}>{confirmMain ? 'Make current anyway' : 'Make current'}</button></Hint>
                {confirmMain && <span className="small bad">This list isn't legal.</span>}
              </div>
            )}
          </div>
        </div>
      )}
      {data.versions.length === 1 && v.notes && <div className="muted deck-notes">{v.notes}</div>}
      {next && (
        <div className="deck-event small">
          <a href={`#/events/${next.id}`}>{next.name}</a>, {eventDates(next)}
          {next.focusFrom && next.focusFrom > next.window.from ? ` · focus since ${fmtDate(next.focusFrom)}` : ''}
          {pilots.length > 0 && ` · lists by ${pilots.join(' and ')}`}
        </div>
      )}
      {errors.map((i) => <div key={i.message} className="bad">{i.message}</div>)}
      {!!v.gaps?.length && <div className="warn">{gapLine(v.gaps)}</div>}

      <div className="tabs">
        <button className={`btn small ${tab === 'list' ? 'on' : 'ghost'}`} onClick={() => setTab('list')} aria-pressed={tab === 'list'}>Decklist</button>
        <button className={`btn small ${tab === 'stats' ? 'on' : 'ghost'}`} onClick={() => setTab('stats')} aria-pressed={tab === 'stats'}>Stats</button>
        <button className={`btn small ${tab === 'guide' ? 'on' : 'ghost'}`} onClick={() => setTab('guide')} aria-pressed={tab === 'guide'}>Sideboard guide</button>
        <button className={`btn small ${tab === 'hands' ? 'on' : 'ghost'}`} onClick={() => setTab('hands')} aria-pressed={tab === 'hands'}>Hands</button>
        {!!(evs.data?.upcoming.length || evs.data?.past.length) && <button className={`btn small ${tab === 'events' ? 'on' : 'ghost'}`} onClick={() => setTab('events')} aria-pressed={tab === 'events'}>Events</button>}
      </div>
      {tab === 'events' && evs.data ? <DeckEventsTab d={evs.data} onPick={(vid) => { setSel(vid); setTab('list'); }} /> : tab === 'hands' ? <HandsTab key={v.id} data={data} v={v} /> : tab === 'guide' ? <GuideTab data={data} v={v} onChange={reload} /> : tab === 'stats' ? <StatsTab key={v.id} main={v.main} cards={data.cards} /> : (
        <>
          <Decklist main={v.main} side={v.side} cards={data.cards} mainCount={v.mainCount} sideCount={v.sideCount} extra={<><ManaCurve main={v.main} cards={data.cards} /><StatsSummary main={v.main} cards={data.cards} onOpen={() => setTab('stats')} /></>} gaps={Object.fromEntries((v.gaps ?? []).map((g) => [g.name, g.why]))} />
          <CardNotes deckId={data.deck.id} />
        </>
      )}
      {editing && <ImportModal deck={data} base={editing.base} newVariant={editing.newVariant} onClose={() => setEditing(null)} onDone={(_, nv) => { setEditing(null); setSel(nv ?? null); refresh(); }} />}
      {exporting && <ExportModal versionId={v.id} onClose={() => setExporting(false)} />}
    </section>
  );
}

/** The sideboard guide of the selected build. A new version starts with a copy of its parent's guide. */
function GuideTab({ data, v, onChange }: { data: DeckDetail; v: VersionView; onChange: () => void }) {
  const toast = useToast();
  const newest = (vid: string) => data.guides.filter((g) => g.deckVersionId === vid).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))[0];
  // A guide just started stays out of the deck's guides until something is written in it.
  const [started, setStarted] = useState<{ versionId: string; id: string } | null>(null);
  const guide = newest(v.id) ?? (started?.versionId === v.id ? { id: started.id } : undefined);
  if (guide) return <GuideEditor key={guide.id} id={guide.id} onChanged={onChange} />;
  // Nearest ancestor with a guide.
  const byId = new Map(data.versions.map((x) => [x.id, x]));
  let p = v.parentId ? byId.get(v.parentId) : undefined;
  while (p && !newest(p.id)) p = p.parentId ? byId.get(p.parentId) : undefined;
  const from = p && newest(p.id);
  const start = async () => {
    try { const g = await api<{ id: string }>('/guides', { body: { deckVersionId: v.id, copyFrom: from?.id } }); setStarted({ versionId: v.id, id: g.id }); onChange(); }
    catch (e: any) { toast(e.message); }
  };
  return (
    <div className="empty col" style={{ alignItems: 'center' }}>
      <div>No guide for v{v.number} yet.</div>
      <button className="btn primary" onClick={start}>{from ? `Copy the guide from v${p!.number}` : 'Start a guide'}</button>
    </div>
  );
}

function ExportModal({ versionId, onClose }: { versionId: string; onClose: () => void }) {
  const [fmt, setFmt] = useState<'arena' | 'mtgo'>('arena');
  const [text, setText] = useState('');
  const toast = useToast();
  useEffect(() => { api<string>(`/versions/${versionId}/export?format=${fmt}`, { text: true }).then(setText); }, [versionId, fmt]);
  return (
    <Modal title="Export" onClose={onClose}>
      <div className="bar" style={{ gap: 8 }}>
        <button className={`btn small ${fmt === 'arena' ? 'on' : ''}`} onClick={() => setFmt('arena')}>Arena</button>
        <button className={`btn small ${fmt === 'mtgo' ? 'on' : ''}`} onClick={() => setFmt('mtgo')}>MTGO</button>
        <div className="grow" />
        <button className="btn primary small" onClick={() => navigator.clipboard.writeText(text).then(() => toast('Copied'))}>Copy</button>
      </div>
      <textarea className="textarea" readOnly value={text} rows={16} aria-label="Decklist" />
    </Modal>
  );
}

/** A teammate saved a newer version while this one was being edited: what they changed, and a list with both edits. */
interface EditClash { error: string; latest: { id: string; number: number }; changes: DiffLine[]; merged: string }

/** Card changes, e.g. "+1 Opt". */
const DiffLines = ({ diff }: { diff: DiffLine[] }) => (
  <div style={{ display: 'flex', flexWrap: 'wrap', gap: '4px 14px' }}>
    {diff.map((d) => (
      <span key={d.zone + d.name} className={d.after > d.before ? 'good' : 'warn'}>
        {d.after > d.before ? '+' : '−'}{Math.abs(d.after - d.before)} {d.name}{d.zone === 'side' ? ' (side)' : ''}
      </span>
    ))}
  </div>
);

interface Preview { mainCount: number; sideCount: number; unknown: string[]; unreadable: string[]; issues: Issue[] }

/**
 * New deck; a new version of `deck` on the line of `base`; or, with `newVariant`, a new variant starting from `base`.
 */
/** `fresh` starts a new deck with a name and format filled in (the Metagame page's Make a deck); `format` is the format a plain import goes into. */
export function ImportModal({ deck, base, newVariant, fresh, format: newFormat, onClose, onDone }: { deck?: DeckDetail; base?: VersionView; newVariant?: boolean; fresh?: { name: string; format: string }; format?: string; onClose: () => void; onDone: (deckId: string, versionId?: string) => void }) {
  const latest = base ?? deck?.versions.filter((v) => !v.variant).at(-1) ?? deck?.versions.at(-1);
  const [name, setName] = useState(deck?.deck.name ?? fresh?.name ?? '');
  const [variantName, setVariantName] = useState('');
  const [share, setShare] = useState(deck?.deck.fieldShare !== undefined ? String(Math.round(deck.deck.fieldShare * 100)) : '');
  const [text, setText] = useState(latest ? exportArena(latest) : '');
  const [notes, setNotes] = useState('');
  const [preview, setPreview] = useState<Preview | null>(null);
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  // The version this edit builds on: the one opened, or a newer one a teammate saved meanwhile
  // that the editor has been shown.
  const [baseId, setBaseId] = useState(latest?.id);
  const [clash, setClash] = useState<EditClash | null>(null);
  const toast = useToast();
  const debounced = useDebounced(text, 350);
  const format = deck?.deck.format ?? fresh?.format ?? newFormat ?? 'standard';
  useEffect(() => {
    if (!debounced.trim()) { setPreview(null); return; }
    api<Preview>('/parse', { body: { text: debounced, format } }).then(setPreview).catch(() => setPreview(null));
  }, [debounced, format]);
  const unchanged = useMemo(() => !!latest && text === exportArena(latest), [latest, text]);

  const save = async (from = baseId) => {
    setBusy(true); setErr('');
    try {
      const fieldShare = share.trim() === '' ? null : Number(share) / 100;
      if (deck && newVariant) {
        const nv = await api<VersionView>(`/decks/${deck.deck.id}/versions`, { body: { text, notes, variant: variantName, parentId: latest?.id, newVariant: true } });
        toast(`Saved ${variantName} v${nv.number}`);
        onDone(deck.deck.id, nv.id);
      } else if (deck) {
        const meta: Record<string, unknown> = {};
        if (name !== deck.deck.name) meta.name = name;
        if ((fieldShare ?? undefined) !== deck.deck.fieldShare) meta.fieldShare = fieldShare;
        if (Object.keys(meta).length) await api(`/decks/${deck.deck.id}`, { method: 'PATCH', body: meta });
        const nv = unchanged ? undefined : await api<VersionView>(`/decks/${deck.deck.id}/versions`, { body: { text, notes, variant: latest?.variant, base: from } });
        toast(nv ? `Saved v${nv.number}` : 'Saved');
        onDone(deck.deck.id, nv?.id);
      } else {
        const r = await api<{ deck: { id: string } }>('/decks', { body: { name, format, focus: false, text, notes, fieldShare: fieldShare ?? undefined, ...(fresh ? { kind: 'gauntlet' } : {}) } });
        onDone(r.deck.id);
      }
    } catch (e: any) {
      const body = e instanceof ApiError ? (e.body as (EditClash & { conflict?: boolean }) | undefined) : undefined;
      if (body?.conflict) setClash({ latest: body.latest, changes: body.changes, merged: body.merged, error: e.message });
      else setErr(e.message);
    } finally { setBusy(false); }
  };
  const errors = preview?.issues.filter((i) => i.level === 'error' && !preview.unknown.some((u) => i.message.includes(`"${u}"`))) ?? [];

  return (
    <Modal title={newVariant ? `New variant of ${deck?.deck.name}` : deck ? `Edit ${deck.deck.name}${latest?.variant ? ` · ${latest.variant}` : ''}` : 'Import deck'} onClose={onClose}>
      {newVariant ? (
        <div className="bar">
          <label className="field grow">Name<input className="input" value={variantName} onChange={(e) => setVariantName(e.target.value)} autoFocus maxLength={40} /></label>
          <span className="small muted" style={{ alignSelf: 'flex-end', paddingBottom: 12 }}>From v{latest?.number}</span>
        </div>
      ) : (
        <div className="bar">
          <label className="field grow">Name<input className="input" value={name} onChange={(e) => setName(e.target.value)} autoFocus={!deck} /></label>
          <label className="field" style={{ width: 110 }}><span><Term tip="This deck's share of the metagame, if it's in it. Weights the Field win rate on Matchups.">Meta share %</Term></span><input className="input" inputMode="decimal" value={share} onChange={(e) => setShare(e.target.value)} /></label>
        </div>
      )}
      <textarea className="textarea" rows={16} aria-label="Decklist" placeholder="Paste a list from Arena or MTGO" value={text} onChange={(e) => setText(e.target.value)} />
      {deck && !unchanged && <input className="input" placeholder="What changed and why" value={notes} onChange={(e) => setNotes(e.target.value)} aria-label="Change note" />}
      {preview && (
        <div className="col small" style={{ gap: 4 }}>
          <div className="muted">{preview.mainCount} main · {preview.sideCount} side</div>
          {preview.unknown.map((u) => <div key={u} className="bad">Unknown card: {u}</div>)}
          {preview.unreadable.map((u) => <div key={u} className="bad">Can't read: {u}</div>)}
          {errors.map((i) => <div key={i.message} className="bad">{i.message}</div>)}
        </div>
      )}
      {clash && (
        <div className="card conn-line col" role="alert" style={{ gap: 8, marginBottom: 0 }}>
          <div>{clash.error}</div>
          <DiffLines diff={clash.changes} />
          <div className="bar" style={{ gap: 8 }}>
            <button className="btn small" onClick={() => { setText(clash.merged); setBaseId(clash.latest.id); setClash(null); }}>Add these to my list</button>
            <button className="btn small" disabled={busy} onClick={() => { setBaseId(clash.latest.id); setClash(null); void save(clash.latest.id); }}>Save mine without them</button>
          </div>
        </div>
      )}
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={busy || !!clash || !name.trim() || !text.trim() || (newVariant && (!variantName.trim() || unchanged))} onClick={() => void save()}>{newVariant ? 'Create variant' : 'Save'}</button></div>
    </Modal>
  );
}

/** A deck named while logging a match, with no list yet. */
function NoList({ data, onChange }: { data: DeckDetail; onChange: () => void }) {
  const [editing, setEditing] = useState(false);
  return (
    <section className="card col" style={{ flex: '999 1 520px', gap: 20 }} aria-label={data.deck.name}>
      <div className="bar"><h2>{data.deck.name}</h2><div className="grow" /><button className="btn small" onClick={() => setEditing(true)}>Add list</button></div>
      <div className="muted">No list yet.</div>
      {editing && <ImportModal deck={data} onClose={() => setEditing(false)} onDone={() => { setEditing(false); onChange(); }} />}
    </section>
  );
}

interface CardNote { name: string; main: number; side: number; notes: { matchId: string; date: string; opponent: string; result: string; game: number; text: string }[] }

/** What match notes say about each card in the newest list, most-discussed first. */
function CardNotes({ deckId }: { deckId: string }) {
  const { data } = useApi<CardNote[]>(`/decks/${deckId}/card-notes`);
  const [open, setOpen] = useState<string | null>(null);
  if (!data?.length) return null;
  return (
    <div className="col" style={{ gap: 4 }}>
      <h3 style={{ fontSize: 16, marginBottom: 8 }}>In match notes</h3>
      {data.map((c) => (
        <div key={c.name} className="col" style={{ gap: 6 }}>
          <button className="link" style={{ color: 'var(--ink)', textAlign: 'left', display: 'flex', gap: 12, padding: '6px 0' }} onClick={() => setOpen(open === c.name ? null : c.name)} aria-expanded={open === c.name}>
            <span style={{ flex: 1 }}>{c.name}</span>
            <span className="muted small">{[c.main && `${c.main} main`, c.side && `${c.side} side`].filter(Boolean).join(', ')}</span>
            <span className="muted small" style={{ width: 24, textAlign: 'right' }}>{c.notes.length}</span>
          </button>
          {open === c.name && c.notes.map((n, i) => (
            <div key={i} className="small" style={{ paddingLeft: 12, borderLeft: '2px solid var(--line)' }}>
              <span className="muted">{fmtDate(n.date)} · vs {n.opponent} {n.result}{n.game ? ` · G${n.game}` : ''}</span>
              <div>{n.text}</div>
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
