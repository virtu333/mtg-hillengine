import { Fragment, useEffect, useMemo, useRef, useState } from 'react';
import { api, ApiError } from '../api.ts';
import { exportArena, type DiffLine } from '../../shared/decklist.ts';
import { playableInPhase } from '../../shared/phase.ts';
import { gapLine } from '../../shared/cardGaps.ts';
import { formatName, useFormat } from '../format.tsx';
import { fmtDate, go, Hint, Menu, Modal, rec, Term, useApi, useDebounced, useToast } from '../ui.tsx';
import { Decklist } from '../decklist.tsx';
import { ColorFilter, CurveCard, StatsTab } from '../stats.tsx';
import { Art } from '../picture.tsx';
import { drawable, field, p100, sure, teamRates, useOutsideRates, type Rate } from '../rates.tsx';
import type { Matrix } from '../../shared/analytics.ts';
import { findDeck } from '../deckfilter.ts';
import { ColorPips } from '../colors.tsx';
import { BuildTree, linesOf } from '../builds.tsx';
import { usePlay } from '../play.tsx';
import { GuideEditor } from './Guides.tsx';
import { HandsTab } from '../hands.tsx';
import { ALL_TIP, FOCUS_TIP, META_TIP, SHARE_TIP } from '../terms.ts';

const SORT_KEY = 'cw.decks.sort';
import { useMe } from '../auth.tsx';
import { COUNTED_MODES, isFocus } from '../../shared/model.ts';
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

export function DecksPage({ id, tab, at }: { id?: string; tab?: string; at?: string }) {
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
  const shareTip = refresh.data?.last ? `${SHARE_TIP.slice(0, -1)}, from ${refresh.data.source}. Updated ${fmtDate(refresh.data.last.at)}.` : SHARE_TIP;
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

  const none = decks.data && !live.length;
  return (
    <>
      <div className={`decks${id ? ' open' : ''}`}>
        <aside className="rail">
          <h1 className="rail-h">Decks</h1>
          <input className="input" type="search" aria-label="Find a deck or card" placeholder="Find a deck or card" value={q} onChange={(e) => setQ(e.target.value)} />
          <ColorFilter value={colors} onChange={setColors} />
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
          <div className="rail-foot">
            <button className="btn" onClick={() => setImporting(true)}>Import a deck</button>
            {admin && <UpdateShares format={format} wait={refresh.data?.wait ?? 0} last={refresh.data?.last?.at} onDone={() => { refresh.reload(); decks.reload(); }} />}
          </div>
        </aside>
        {none ? <div className="empty">No {formats.length > 1 ? `${formatName(format)} ` : ''}decks yet. Import a list from Arena or MTGO.</div>
          : selected && <DeckView key={selected} id={selected} tab={tab} at={at} onChange={decks.reload} />}
      </div>
      {importing && <ImportModal format={format} onClose={() => setImporting(false)} onDone={(newId) => { setImporting(false); decks.reload(); go('decks', newId); }} />}
    </>
  );
}

/** Admins only: fetch the shares now, from MTGGoldfish or else MTGO. Once a day; the weekly run happens on its own. */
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
  const tip = wait > 0 ? `Updated ${last ? fmtDate(last) : 'today'}. You can update again in ${Math.ceil(wait / 3_600_000)} h.` : 'Fetch meta shares now and add new archetypes. Also runs weekly.';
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

const TABS = [['list', 'Decklist'], ['guide', 'Sideboard guide'], ['matchups', 'Matchups'], ['hands', 'Hands'], ['stats', 'Stats'], ['events', 'Events']] as const;
type Tab = (typeof TABS)[number][0];

/** One deck. The tab is in the address (#/decks/<id>/guide), so a link can open the guide on a matchup (`at`). */
function DeckView({ id, tab: asked, at, onChange }: { id: string; tab?: string; at?: string; onChange: () => void }) {
  const { data, reload, error } = useApi<DeckDetail>(`/decks/${id}`);
  const [sel, setSel] = useState<string | null>(null);
  const evs = useApi<DeckEvents>(`/decks/${id}/events`, [id]);
  const [confirmMain, setConfirmMain] = useState(false);
  const [editing, setEditing] = useState<{ base: VersionView; newVariant: boolean } | null>(null);
  const [exporting, setExporting] = useState(false);
  const [picturing, setPicturing] = useState(false);
  const newer = useApi<Newer>(`/decks/${id}/newer`, [id]);
  const [comparing, setComparing] = useState(false);
  const [showVersions, setShowVersions] = useState(false);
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
  const hasEvents = !!(evs.data?.upcoming.length || evs.data?.past.length);
  const tab: Tab = TABS.some(([t]) => t === asked) && (asked !== 'events' || hasEvents || !evs.data) ? (asked as Tab) : 'list';
  const setTab = (t: Tab) => go(...['decks', id, ...(t === 'list' ? [] : [t])]);
  const copy = async () => {
    try { await navigator.clipboard.writeText(await api<string>(`/versions/${v.id}/export?format=arena`, { text: true })); toast('Copied for Arena'); }
    catch { setExporting(true); }
  };
  const label = v.variant ? `${v.variant}, version ${v.number}` : v.id === mainTip.id ? `Version ${v.number}, current` : `Version ${v.number}`;
  const many = data.versions.length > 1;

  return (
    <section className="deck" aria-label={data.deck.name}>
      <Art className="deck-art" image={data.picture?.image} />
      <header className="deck-head">
        <a href="#/decks" className="phone-only small quiet">All decks</a>
        <div className="deck-name"><h1>{data.deck.name}</h1><ColorPips colors={data.colors} size={17} /></div>
        <div className="deck-line">
          <button className="btn" aria-expanded={showVersions} onClick={() => setShowVersions(!showVersions)}>{label}<Chevron /></button>
          {(v.notes || v.diff.length > 0) && !showVersions && <span className="muted deck-note" title={v.notes}>{v.notes || changeLine(v.diff)}</span>}
          <div className="grow" />
          <div className="deck-actions">
            {playable && <button className="btn primary" onClick={() => play({ deckId: data.deck.id, versionId: tip.id })}>Play</button>}
            <button className="btn" onClick={() => setEditing({ base: tip, newVariant: false })}>Edit</button>
            <button className="btn wide-only" onClick={() => void copy()}>Copy list</button>
            <Menu label="More for this deck" button={<>More<Chevron /></>}>
              <button className="narrow-only" onClick={() => void copy()}>Copy list</button>
              <button onClick={() => setExporting(true)}>Export</button>
              <button title="A named alternate build, kept beside the main list." onClick={() => setEditing({ base: v, newVariant: true })}>New variant</button>
              <button onClick={() => void pin()} title={focus ? 'Turn it off when the team moves on.' : 'Top of the list, on Home, and a row on Matchups.'}>{focus ? 'Take off focus decks' : 'Make a focus deck'}</button>
              <button onClick={() => setPicturing(true)}>Change picture</button>
            </Menu>
          </div>
        </div>
        <nav className="utabs" aria-label="Deck">
          {TABS.filter(([t]) => t !== 'events' || hasEvents).map(([t, text]) => <a key={t} href={`#/decks/${id}${t === 'list' ? '' : `/${t}`}`} className={`${tab === t ? 'on' : ''}${t === 'matchups' ? ' narrow-only' : ''}`} aria-current={tab === t ? 'page' : undefined}>{text}</a>)}
        </nav>
      </header>
      {showVersions && (
        <div className="builds">
          {many && <BuildTree versions={data.versions} selected={v.id} onSelect={(id) => { setSel(id); setConfirmMain(false); }} records={data.records} finals={finals} />}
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
      {errors.map((i) => <div key={i.message} className="bad">{i.message}</div>)}
      {!!v.gaps?.length && <div className="warn">{gapLine(v.gaps)}</div>}
      {newer.data?.list && v.id === mainTip.id && tab === 'list' && <div><button className="link small" onClick={() => setComparing(true)}>Newer list from {fmtDate(newer.data.list.date)}</button></div>}

      {tab === 'events' ? evs.data && <DeckEventsTab d={evs.data} onPick={(vid) => { setSel(vid); setTab('list'); }} />
        : tab === 'hands' ? <HandsTab key={v.id} data={data} v={v} />
        : tab === 'guide' ? <GuideTab data={data} v={v} at={at} onChange={reload} />
        : tab === 'stats' ? <StatsTab key={v.id} main={v.main} cards={data.cards} />
        : (
          <div className={`deck-cols${tab === 'matchups' ? ' only-side' : ''}`}>
            <div className="deck-list"><Decklist main={v.main} side={v.side} cards={data.cards} mainCount={v.mainCount} sideCount={v.sideCount} gaps={Object.fromEntries((v.gaps ?? []).map((g) => [g.name, g.why]))} /></div>
            <div className="deck-side">
              <DeckMatchups deck={data.deck} />
              <CurveCard main={v.main} cards={data.cards} onOpen={() => setTab('stats')} />
              <CardNotes deckId={data.deck.id} />
            </div>
          </div>
        )}
      {editing && <ImportModal deck={data} base={editing.base} newVariant={editing.newVariant} onClose={() => setEditing(null)} onDone={(_, nv) => { setEditing(null); setSel(nv ?? null); refresh(); }} />}
      {picturing && <PictureModal data={data} v={v} onClose={() => setPicturing(false)} onDone={() => { setPicturing(false); refresh(); }} />}
      {comparing && newer.data?.list && <NewerModal deckId={id} from={newer.data} onClose={() => setComparing(false)} onDone={(vid) => { setComparing(false); setSel(vid); newer.reload(); refresh(); }} />}
      {exporting && <ExportModal versionId={v.id} onClose={() => setExporting(false)} />}
    </section>
  );
}

const Chevron = () => <svg width="10" height="6" viewBox="0 0 10 6" aria-hidden="true" style={{ marginLeft: 8 }}><path d="M1 1l4 4 4-4" stroke="currentColor" strokeWidth="1.5" fill="none" /></svg>;
const changeLine = (diff: DiffLine[]) => diff.map((d) => `${d.after > d.before ? '+' : '−'}${Math.abs(d.after - d.before)} ${d.name}`).join(', ');

/** Pick the card whose art stands for the deck here and on Home. */
function PictureModal({ data, v, onClose, onDone }: { data: DeckDetail; v: VersionView; onClose: () => void; onDone: () => void }) {
  const [err, setErr] = useState('');
  const names = [...new Set([...v.main, ...v.side].map((e) => e.name))].filter((n) => data.cards[n]?.image && !/\bBasic\b/.test(data.cards[n].typeLine));
  const set = async (art: string | null) => {
    try { await api(`/decks/${data.deck.id}`, { method: 'PATCH', body: { art } }); onDone(); } catch (e: any) { setErr(e.message); }
  };
  return (
    <Modal title="Change picture" onClose={onClose} wide>
      {data.deck.art && <button className="link small" style={{ alignSelf: 'flex-start' }} onClick={() => void set(null)}>Choose for me</button>}
      {err && <div className="bad">{err}</div>}
      <div className="picture-grid">
        {names.map((n) => <button key={n} aria-pressed={data.picture?.name === data.cards[n].name} onClick={() => void set(n)}><Art image={data.cards[n].image} /><span className="small">{n}</span></button>)}
      </div>
    </Modal>
  );
}

/** How the deck does against the field, from outside results beside ours. A deck with no results of its own shows how the focus decks do against it. */
function DeckMatchups({ deck }: { deck: DeckDetail['deck'] }) {
  const outside = useOutsideRates(deck.format);
  const matrix = useApi<Matrix>(`/analytics/matrix?modes=${COUNTED_MODES}&current=0&format=${deck.format}`).data;
  const team = useMemo(() => matrix && teamRates(matrix), [matrix]);
  if (!outside || !team) return null;
  const flip = (r?: Rate): Rate | undefined => r && { ...r, p: 1 - r.p, lo: 1 - r.hi, hi: 1 - r.lo, w: r.l, l: r.w };
  const own = isFocus(deck) || outside.rows.some((r) => r.deck.id === deck.id && Object.values(r.rates).some((x) => x.n));
  const columns = [...new Map([...outside.columns, ...team.columns].map((d) => [d.id, d])).values()];
  const of = (r: typeof outside, a: string, b: string) => r.rows.find((x) => x.deck.id === a)?.rates[b];
  const lines = (own ? field(columns, 11).shown : [...new Map([...outside.rows, ...team.rows].map((r) => [r.deck.id, r.deck])).values()].filter(isFocus))
    .filter((d) => d.id !== deck.id).map((d) => ({ d, out: own ? of(outside, deck.id, d.id) : of(outside, d.id, deck.id), ours: own ? of(team, deck.id, d.id) ?? flip(of(team, d.id, deck.id)) : of(team, d.id, deck.id) }))
    .filter((x) => x.out?.n || x.ours?.n);
  if (!lines.length) return null;
  const whole = own ? outside.rows.find((r) => r.deck.id === deck.id)?.field : undefined;
  // The Matchups page has a row for each focus deck.
  const link = (d: DeckDetail['deck']) => (isFocus(deck) ? `#/matchups/${encodeURIComponent(deck.id)}/${encodeURIComponent(d.id)}` : isFocus(d) ? `#/matchups/${encodeURIComponent(d.id)}/${encodeURIComponent(deck.id)}` : undefined);
  return (
    <section className="card side-card">
      <div className="bar" style={{ alignItems: 'baseline', flexWrap: 'nowrap' }}><h2 className="grow">{own ? 'Matchups' : 'Focus decks against it'}</h2>{whole && <span className="fig" style={{ fontSize: 21 }} title="Against the whole field, from outside results">{(whole.winRate * 100).toFixed(1)}%</span>}</div>
      <div className="dm small muted" aria-hidden="true"><span /><span /><span>Outside</span><span>Ours</span></div>
      {lines.map(({ d, out, ours }) => {
        const r = drawable(out) ? out : undefined, reach = r ? Math.min(1, Math.abs(r.p - 0.5) / 0.27) * 50 : 0;
        return (
          <a key={d.id} className="dm" href={link(d)}>
            <span className="ellipsis">{d.name}</span>
            <span className="mu-bar" aria-hidden="true">{r && <i className={`${r.p >= 0.5 ? 'up' : 'down'}${sure(r) ? '' : ' pale'}`} style={r.p >= 0.5 ? { left: '50%', width: `${reach}%` } : { right: '50%', width: `${reach}%` }} />}</span>
            <span>{r ? `${p100(r.p)}%` : '—'}</span>
            <span className="muted">{ours?.n ? `${ours.w}–${ours.l}` : '—'}</span>
          </a>
        );
      })}
    </section>
  );
}

/** The sideboard guide of the selected build. A new version starts with a copy of its parent's guide. */
function GuideTab({ data, v, at, onChange }: { data: DeckDetail; v: VersionView; at?: string; onChange: () => void }) {
  const toast = useToast();
  const newest = (vid: string) => data.guides.filter((g) => g.deckVersionId === vid).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))[0];
  // A guide just started stays out of the deck's guides until something is written in it.
  const [started, setStarted] = useState<{ versionId: string; id: string } | null>(null);
  const guide = newest(v.id) ?? (started?.versionId === v.id ? { id: started.id } : undefined);
  if (guide) return <GuideEditor key={guide.id} id={guide.id} at={at} onChanged={onChange} />;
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

/** A recent MTGO list for a meta deck, when its own has aged (server/mtgo.ts). `variant`: it goes beside the current list, which someone has changed. */
interface Newer { list: { id: number; player: string; event: string; date: string; rank?: number; record?: string; diff: DiffLine[]; gaps: { name: string; why: string }[] } | null; variant?: string | null }

function NewerModal({ deckId, from, onClose, onDone }: { deckId: string; from: Newer; onClose: () => void; onDone: (versionId: string) => void }) {
  const l = from.list!;
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const add = async () => {
    setBusy(true);
    try { const v = await api<VersionView>(`/decks/${deckId}/newer`, { body: { id: l.id } }); toast(from.variant ? `Added as ${from.variant}` : `Current is now v${v.number}`); onDone(v.id); }
    catch (e: any) { toast(e.message); setBusy(false); }
  };
  return (
    <Modal title="Newer list" onClose={onClose}>
      <div>{[l.event, fmtDate(l.date), l.player, l.rank ? `place ${l.rank}` : '', l.record].filter(Boolean).join(' · ')}</div>
      <DiffLines diff={l.diff} />
      {!!l.gaps.length && <div className="warn small">{gapLine(l.gaps)}</div>}
      <div className="bar">
        <span className="grow small muted">{from.variant ? 'Goes beside your list as a variant.' : 'The list it replaces stays under versions.'}</span>
        <button className="btn primary" disabled={busy} onClick={add}>{from.variant ? 'Add as a variant' : 'Use this list'}</button>
      </div>
    </Modal>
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
    <section className="deck col" style={{ gap: 20 }} aria-label={data.deck.name}>
      <a href="#/decks" className="phone-only small quiet">All decks</a>
      <div className="bar"><h1>{data.deck.name}</h1><div className="grow" /><button className="btn primary" onClick={() => setEditing(true)}>Add list</button></div>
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
    <section className="card side-card">
      <h2 style={{ marginBottom: 8 }}>In match notes</h2>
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
    </section>
  );
}
