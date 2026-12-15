import { Fragment, useEffect, useMemo, useRef, useState, type ClipboardEvent } from 'react';
import { api } from '../api.ts';
import { ColorPips } from '../colors.tsx';
import { fmtDate, go, Hint, Modal, today, useApi, useToast } from '../ui.tsx';
import { useMe } from '../auth.tsx';
import { ImportModal } from './Decks.tsx';
import { shrink } from './Events.tsx';
import { parseNumbers, SITE_LABEL, type MetaNumbers, type MetaRow, type NameMatch, type NameSite, type NumberKind, type NumberRow, type Opponent, type Rate, type Unmatched } from '../../shared/metagame.ts';
import type { DeckSummary } from '../types.ts';
import { useFormat as useNavFormat } from '../format.tsx';

const FORMAT_KEY = 'cw.meta.format';
const FORMATS = [['standard', 'Standard'], ['pioneer', 'Pioneer'], ['modern', 'Modern']] as const;
/** Opponents with fewer matches than this are too noisy to call best or worst. */
const MIN_MATCHES = 20;

interface Page {
  format: string;
  windows: { now: { from: string; to: string }; before: { from: string; to: string } };
  mtgoError?: string;
  mtgoLists?: number;
  goldfish: { at: string } | null;
  arena: { id: string; title: string; date: string; by: string } | null;
  challenge: { name: string; date: string; players: number; lists: number } | null;
  rows: MetaRow[];
  other: { mtgo: number; goldfish: number; arena: number };
  unmatched: number;
  events: { source: 'mtgo' | 'team'; id: string; name: string; date: string; players?: number; lists?: number; top: { label: string; deckId?: string; count?: number; share: number }[]; link?: string; by?: string }[];
  reads: MetaNumbers[];
}

/** 0.1232 -> "12.3%" */
const share = (x?: number) => (x === undefined ? '' : `${(x * 100).toFixed(1)}%`);
const span = (w: { from: string; to: string }) => {
  const a = fmtDate(w.from), b = fmtDate(w.to);
  return a.split(' ')[0] === b.split(' ')[0] ? `${a}–${b.split(' ')[1]}` : `${a} – ${b}`;
};

/**
 * The page's format. Its own picker covers every format with meta numbers; once the nav's format
 * switch is showing, the two move together for the formats the switch has.
 */
function useFormat(): [string, (f: string) => void] {
  const nav = useNavFormat();
  const switching = nav.formats.length > 1;
  const [f, setF] = useState(() => { try { return localStorage.getItem(FORMAT_KEY) || 'standard'; } catch { return 'standard'; } });
  const set = (x: string) => { try { localStorage.setItem(FORMAT_KEY, x); } catch { /* storage blocked */ } setF(x); };
  useEffect(() => { if (switching) set(nav.format); }, [switching, nav.format]);
  return [f, (x) => { set(x); if (switching && nav.formats.includes(x)) nav.setFormat(x); }];
}

export function MetagamePage({ id }: { id?: string }) {
  const [format, setFormat] = useFormat();
  if (id === 'names') return <DeckNames format={format} />;
  return <Metagame format={format} setFormat={setFormat} selected={id} />;
}

type SortKey = 'name' | 'mtgo' | 'change' | 'goldfish' | 'arena' | 'challenge';

function Metagame({ format, setFormat, selected }: { format: string; setFormat: (f: string) => void; selected?: string }) {
  const page = useApi<Page>(`/metagame?format=${format}`);
  const decks = useApi<DeckSummary[]>('/decks');
  const [adding, setAdding] = useState<NumberKind | null>(null);
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: 'mtgo', desc: true });
  const p = page.data;
  const colors = useMemo(() => new Map((decks.data ?? []).map((d) => [d.id, d])), [decks.data]);
  const change = (r: MetaRow) => (r.mtgo === undefined ? undefined : r.mtgo - (r.mtgoBefore ?? 0));
  const rows = useMemo(() => {
    const val = (r: MetaRow): number | string | undefined => sort.key === 'name' ? r.name.toLowerCase() : sort.key === 'change' ? change(r) : r[sort.key];
    return [...(p?.rows ?? [])].sort((a, b) => {
      const x = val(a), y = val(b);
      if (x === undefined || y === undefined) return x === y ? a.name.localeCompare(b.name) : x === undefined ? 1 : -1;
      const c = typeof x === 'string' ? x.localeCompare(y as string) : (x as number) - (y as number);
      return (sort.desc ? -c : c) || a.name.localeCompare(b.name);
    });
  }, [p, sort]);
  const pick = selected && p?.rows.some((r) => r.deckId === selected) ? selected : rows[0]?.deckId;
  const top = Math.max(0.0001, ...rows.map((r) => r.mtgo ?? 0));
  const th = (key: SortKey, label: string, sub?: string, tip?: string) => {
    const on = sort.key === key;
    const btn = (
      <button type="button" className="link mg-sort" aria-pressed={on} onClick={() => setSort((s) => ({ key, desc: s.key === key ? !s.desc : key !== 'name' }))}>
        {label}{on ? (sort.desc ? ' ↓' : ' ↑') : ''}
      </button>
    );
    return <th className={key === 'name' ? '' : 'num'} aria-sort={on ? (sort.desc ? 'descending' : 'ascending') : undefined}>{tip ? <Hint tip={tip}>{btn}</Hint> : btn}{sub && <div className="mg-sub">{sub}</div>}</th>;
  };

  return (
    <>
      <div className="bar">
        <h1>Metagame</h1>
        <select className="select mg-format" aria-label="Format" value={format} onChange={(e) => { setFormat(e.target.value); go('metagame'); }}>
          {FORMATS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
        </select>
        <div className="grow" />
        <a href="#/metagame/names" className="btn ghost mg-btnlink">Deck names{p && p.unmatched > 0 ? <span className="mg-count">{p.unmatched}</span> : null}</a>
        <button className="btn" onClick={() => setAdding('arena')}>Add numbers</button>
      </div>
      {page.error && <div className="card bad">{page.error}</div>}
      {!p ? (!page.error && <div className="muted">Loading…</div>) : (
        <div className="row mg-layout">
          <div className="col grow mg-main">
            <div className="card mg-card">
              <table className="t mg-table">
                <thead>
                  <tr>
                    {th('name', 'Deck')}
                    {th('mtgo', 'MTGO', span(p.windows.now), 'Share of MTGO decklists in the last two weeks, from the Videre Project.')}
                    {th('change', 'Change', `vs ${span(p.windows.before)}`, 'Points up or down from the two weeks before.')}
                    {th('goldfish', 'MTGGoldfish', p.goldfish ? fmtDate(p.goldfish.at) : undefined, 'MTGGoldfish’s share, updated weekly.')}
                    {th('arena', 'Arena ladder', p.arena ? fmtDate(p.arena.date) : 'Not added', p.arena ? `${p.arena.title}, added by ${p.arena.by}.` : 'A teammate adds these from a screenshot or a list.')}
                    {th('challenge', 'Challenge', p.challenge ? `${fmtDate(p.challenge.date)}, ${p.challenge.lists} lists` : undefined, p.challenge ? `${p.challenge.name}: decklists of each deck.` : 'The latest MTGO Challenge.')}
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r) => {
                    const ch = change(r);
                    const d = colors.get(r.deckId);
                    return (
                      <tr key={r.deckId} className={`click${r.deckId === pick ? ' mg-on' : ''}`} onClick={() => go('metagame', r.deckId)}>
                        <td>
                          <span className="mg-deck">
                            <span className="pips-col"><ColorPips colors={d?.colors} /></span>
                            <a href={`#/metagame/${r.deckId}`} onClick={(e) => e.stopPropagation()}>{r.name}</a>
                            {r.focus && <span className="focus-dot" role="img" aria-label="Focus deck" title="Focus deck" />}
                          </span>
                        </td>
                        <td className="num">{r.mtgo !== undefined && <span className="mg-share"><span>{share(r.mtgo)}</span><i style={{ width: `${Math.round((r.mtgo / top) * 48)}px` }} /></span>}</td>
                        <td className="num">{ch === undefined ? '' : r.mtgoBefore === undefined ? <span className="muted">New</span>
                          : <span className={Math.abs(ch) >= 0.01 ? (ch > 0 ? 'good' : 'bad') : 'muted'}>{ch > 0 ? '+' : ch < 0 ? '−' : ''}{(Math.abs(ch) * 100).toFixed(1)}</span>}</td>
                        <td className="num">{share(r.goldfish)}</td>
                        <td className="num">{p.arena ? share(r.arena) : <span className="muted">—</span>}</td>
                        <td className="num">{r.challenge ?? ''}</td>
                      </tr>
                    );
                  })}
                  {(p.other.mtgo > 0 || p.other.goldfish > 0) && (
                    <tr className="mg-other">
                      <td><Hint tip="Names on those sites that aren’t matched to one of our decks."><a href="#/metagame/names">Other and not matched</a></Hint></td>
                      <td className="num">{share(p.other.mtgo)}</td><td />
                      <td className="num">{p.goldfish ? share(p.other.goldfish) : ''}</td>
                      <td className="num">{p.arena ? share(p.other.arena) : ''}</td><td />
                    </tr>
                  )}
                </tbody>
              </table>
              <div className="small muted mg-foot">
                {p.mtgoError ? <span className="bad">{p.mtgoError} </span> : null}
                MTGO from the Videre Project, updated daily. MTGGoldfish weekly. Arena and paper numbers are added by the team.
              </div>
            </div>
            <div className="row mg-lists">
              <div className="card col mg-card grow">
                <h3>Recent events</h3>
                {p.events.length === 0 && <div className="muted small">None in the last two weeks.</div>}
                {p.events.map((e) => <EventLine key={e.id} e={e} format={format} onRemoved={page.reload} />)}
                <button className="link small mg-add" onClick={() => setAdding('event')}>Add a paper event</button>
              </div>
              <div className="card col mg-card grow">
                <h3>Reads</h3>
                {p.reads.length === 0 && <div className="muted small">Articles and meta reviews the team found useful.</div>}
                {p.reads.map((r) => <ReadLine key={r.id} r={r} onRemoved={page.reload} />)}
                <button className="link small mg-add" onClick={() => setAdding('read')}>Add a read</button>
              </div>
            </div>
          </div>
          {pick && <DeckPanel key={`${format}:${pick}`} format={format} page={p} row={p.rows.find((r) => r.deckId === pick)!} deck={colors.get(pick)} />}
        </div>
      )}
      {adding && <AddNumbers format={format} kind={adding} decks={(decks.data ?? []).filter((d) => d.format === format && !d.archived)} onClose={() => setAdding(null)} onDone={() => { setAdding(null); page.reload(); }} />}
    </>
  );
}

function Remove({ by, path, onRemoved }: { by: string; path: string; onRemoved: () => void }) {
  const me = useMe();
  const toast = useToast();
  if (!(me?.admin || me?.name === by)) return null;
  const run = async () => {
    if (!window.confirm('Remove these numbers?')) return;
    try { await api(path, { method: 'DELETE' }); onRemoved(); } catch (e: any) { toast(e.message); }
  };
  return <button className="link small muted" onClick={run}>Remove</button>;
}

function EventLine({ e, onRemoved }: { e: Page['events'][number]; format: string; onRemoved: () => void }) {
  const facts = [e.source === 'mtgo' ? 'MTGO' : 'Paper', e.players && `${e.players} players`, e.lists && `${e.lists} lists`].filter(Boolean).join(' · ');
  return (
    <div className="mg-line">
      <div className="bar mg-linehead">
        <span className="mg-date">{fmtDate(e.date)}</span>
        {e.link ? <a href={e.link} target="_blank" rel="noreferrer">{e.name}</a> : <span>{e.name}</span>}
        <div className="grow" />
        <span className="small muted mg-facts">{facts}</span>
        {e.source === 'team' && e.by && <Remove by={e.by} path={`/metagame/numbers/${e.id}`} onRemoved={onRemoved} />}
      </div>
      <div className="small mg-top">
        {e.top.map((t, i) => (
          <Fragment key={t.label}>
            {i > 0 && <span className="muted"> · </span>}
            {t.deckId ? <a href={`#/metagame/${t.deckId}`}>{t.label}</a> : <span>{t.label}</span>}
            <span className="muted"> {t.count ?? share(t.share)}</span>
          </Fragment>
        ))}
      </div>
    </div>
  );
}

function ReadLine({ r, onRemoved }: { r: MetaNumbers; onRemoved: () => void }) {
  return (
    <div className="mg-line">
      <div className="bar mg-linehead">
        <span className="mg-date">{fmtDate(r.date)}</span>
        {r.link ? <a href={r.link} target="_blank" rel="noreferrer">{r.title}</a> : <span>{r.title}</span>}
        {r.author && <span className="small muted">{r.author}</span>}
        <div className="grow" />
        <Remove by={r.by} path={`/metagame/numbers/${r.id}`} onRemoved={onRemoved} />
      </div>
      {r.note && <div className="small mg-top">{r.note}</div>}
    </div>
  );
}

const pct0 = (x: number) => `${Math.round(x * 100)}%`;

/** One deck: its MTGO share and win rate with the likely range, and its best and worst matchups. */
function DeckPanel({ format, page, row, deck }: { format: string; page: Page; row: MetaRow; deck?: DeckSummary }) {
  const detail = useApi<{ names: string[]; opponents: Opponent[]; error?: string }>(`/metagame/deck/${row.deckId}?format=${format}`);
  const ch = row.mtgo !== undefined && row.mtgoBefore !== undefined ? row.mtgo - row.mtgoBefore : undefined;
  const solid = (detail.data?.opponents ?? []).filter((o) => o.rate.n >= MIN_MATCHES).sort((a, b) => b.rate.p - a.rate.p);
  const best = solid.length > 6 ? solid.slice(0, 3) : solid;
  const worst = solid.length > 6 ? solid.slice(-3) : [];
  const slug = deck?.metaSlug;
  return (
    <aside className="card col mg-panel" aria-label={row.name}>
      <div className="bar mg-panelhead">
        <span className="pips-col"><ColorPips colors={deck?.colors} /></span>
        <h2>{row.name}</h2>
      </div>
      {row.mtgo === undefined && !row.winrate ? (
        <div className="small muted">No MTGO numbers under this name. Match its MTGO name on <a href="#/metagame/names">Deck names</a>.</div>
      ) : (
        <>
          {row.mtgo !== undefined && (
            <div className="col mg-stat">
              <div className="mg-label">MTGO share</div>
              <div><span className="mg-big">{share(row.mtgo)}</span> <span className="small muted">{span(page.windows.now)}</span></div>
              <div className="small muted">{row.mtgoBefore === undefined ? `Not seen ${span(page.windows.before)}.` : ch === undefined ? '' : `${Math.abs(ch) < 0.0005 ? 'Same as' : ch > 0 ? `Up ${(ch * 100).toFixed(1)} from` : `Down ${(-ch * 100).toFixed(1)} from`} ${share(row.mtgoBefore)}, ${span(page.windows.before)}.`}</div>
            </div>
          )}
          {row.winrate && <WinRate rate={row.winrate} />}
          <div className="col mg-stat">
            <div className="mg-label">Best and worst, {MIN_MATCHES}+ matches</div>
            {!detail.data ? <div className="small muted">{detail.error ?? 'Loading…'}</div>
              : solid.length === 0 ? <div className="small muted">No opponent with {MIN_MATCHES} matches yet.</div>
              : (
                <table className="mg-vs">
                  <tbody>
                    {best.map((o) => <VsRow key={o.label} o={o} />)}
                    {worst.length > 0 && <tr><td colSpan={3} className="mg-gap" /></tr>}
                    {worst.map((o) => <VsRow key={o.label} o={o} />)}
                  </tbody>
                </table>
              )}
          </div>
          <div className="small muted">MTGO, last 30 days{detail.data && detail.data.names.length > 1 ? `, as ${detail.data.names.join(' and ')}` : detail.data?.names[0] && detail.data.names[0] !== row.name ? `, as ${detail.data.names[0]}` : ''}. Lists there lean to top finishers, so read these as “among good players online”.</div>
        </>
      )}
      <div className="bar small">
        <a href={`#/decks/${row.deckId}`}>Open deck</a>
        {slug && <a href={`https://www.mtggoldfish.com/archetype/${slug}`} target="_blank" rel="noreferrer">MTGGoldfish</a>}
      </div>
    </aside>
  );
}

function WinRate({ rate }: { rate: Rate }) {
  // The bar runs 30% to 70%, where nearly every deck's range falls.
  const x = (v: number) => `${Math.max(0, Math.min(100, ((v - 0.3) / 0.4) * 100))}%`;
  return (
    <div className="col mg-stat">
      <div className="mg-label">MTGO win rate</div>
      <div><span className="mg-big">{pct0(rate.p)}</span> <span className="small muted">Likely {pct0(rate.lo)}–{pct0(rate.hi)} · {rate.n} matches</span></div>
      <div className="mg-range" aria-hidden="true">
        <i className="mg-mid" />
        <b style={{ left: x(rate.lo), width: `calc(${x(rate.hi)} - ${x(rate.lo)})` }} />
        <em style={{ left: x(rate.p) }} />
      </div>
      <div className="mg-axis small muted" aria-hidden="true"><span>30</span><span>50</span><span>70</span></div>
    </div>
  );
}

function VsRow({ o }: { o: Opponent }) {
  return (
    <tr>
      <td>{o.deckId ? <a href={`#/metagame/${o.deckId}`}>{o.label}</a> : o.label}</td>
      <td className={`num ${o.rate.lo > 0.5 ? 'good' : o.rate.hi < 0.5 ? 'bad' : ''}`}>{pct0(o.rate.p)}</td>
      <td className="num small muted">{o.rate.n}</td>
    </tr>
  );
}

// ---------- Add numbers ----------

const KINDS: [NumberKind, string][] = [['arena', 'Arena ladder'], ['event', 'Paper event'], ['read', 'A read']];
interface Pick { label: string; value: string }
/** Select values: a deck id, "other", or "" for leave for later. */
const OTHER = '__other';

function AddNumbers({ format, kind: first, decks, onClose, onDone }: { format: string; kind: NumberKind; decks: DeckSummary[]; onClose: () => void; onDone: () => void }) {
  const reading = useApi<{ available: boolean; on: boolean; left: number; capReached: boolean }>('/events-reading');
  const [kind, setKind] = useState<NumberKind>(first);
  const [f, setF] = useState({ title: '', author: '', link: '', date: today(), players: '', note: '' });
  const [text, setText] = useState('');
  const [image, setImage] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const [picks, setPicks] = useState<Record<string, string>>({});
  const [guessed, setGuessed] = useState<Record<string, NameMatch | null>>({});
  const file = useRef<HTMLInputElement>(null);
  const rows: NumberRow[] = useMemo(() => parseNumbers(text), [text]);
  const site: NameSite = kind === 'arena' ? 'arena' : 'other';
  const r = reading.data;
  const canRead = !!r && r.available && r.on && !r.capReached && r.left > 0;

  // Our deck for each name: what the server matches, until someone picks.
  const names = rows.map((x) => x.name).join('\n');
  useEffect(() => {
    if (!rows.length) { setGuessed({}); return; }
    let live = true;
    api<{ label: string; match: NameMatch | null }[]>('/metagame/names/guess', { body: { format, site, labels: rows.map((x) => x.name) } })
      .then((g) => { if (live) setGuessed(Object.fromEntries(g.map((x) => [x.label, x.match]))); }).catch(() => {});
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [names, format, site]);
  const valueOf = (label: string) => {
    if (label in picks) return picks[label];
    const g = guessed[label];
    return !g ? '' : 'deckId' in g ? g.deckId : OTHER;
  };

  const takeImage = async (blob: Blob) => { setErr(''); try { setImage(await shrink(blob)); } catch (e: any) { setErr(e.message); } };
  const onPaste = (e: ClipboardEvent) => {
    const blob = [...e.clipboardData.items].find((i) => i.type.startsWith('image/'))?.getAsFile();
    if (blob) { e.preventDefault(); takeImage(blob); }
  };
  const read = async () => {
    setErr(''); setBusy(true);
    try {
      const res = await api<{ title: string; date: string; rows: NumberRow[] }>('/metagame/read', { body: { image } });
      setText(res.rows.map((x) => `${x.name}  ${x.share !== undefined ? share(x.share) : x.count}`).join('\n'));
      setF((v) => ({ ...v, title: v.title || res.title, date: res.date || v.date }));
      setImage('');
    } catch (e: any) { setErr(e.message); reading.reload(); } finally { setBusy(false); }
  };
  const save = async () => {
    setErr(''); setBusy(true);
    try {
      const chosen: Pick[] = rows.map((x) => ({ label: x.name, value: valueOf(x.name) }));
      await api('/metagame/numbers', { body: {
        format, kind, title: f.title, author: f.author, link: f.link, date: f.date, note: f.note,
        players: f.players ? Number(f.players) : undefined, rows,
        names: chosen.filter((c) => c.value).map((c) => (c.value === OTHER ? { label: c.label, other: true } : { label: c.label, deckId: c.value })),
      } });
      onDone();
    } catch (e: any) { setErr(e.message); } finally { setBusy(false); }
  };
  const set = (k: keyof typeof f) => (e: { target: { value: string } }) => setF((v) => ({ ...v, [k]: e.target.value }));
  const sum = rows.reduce((n, x) => n + (x.share ?? 0), 0);

  return (
    <Modal title="Add numbers" onClose={onClose}>
      <div className="bar mg-kinds" role="radiogroup" aria-label="What are they">
        {KINDS.map(([k, l]) => (
          <button key={k} type="button" role="radio" aria-checked={kind === k} className={`opt${kind === k ? ' on' : ''}`} onClick={() => setKind(k)}><span className="radio" />{l}</button>
        ))}
      </div>
      <div className="bar">
        <label className="field grow">{kind === 'read' ? 'Title' : kind === 'event' ? 'Event name' : 'Where from'}
          <input className="input" value={f.title} onChange={set('title')} placeholder={kind === 'arena' ? 'Arena ladder, Diamond and up' : kind === 'event' ? 'RCQ, Hartford' : ''} autoFocus />
        </label>
        {kind === 'read' && <label className="field" style={{ width: 180 }}>Author<input className="input" value={f.author} onChange={set('author')} /></label>}
        <label className="field" style={{ width: 160 }}>Date<input className="input" type="date" value={f.date} onChange={set('date')} /></label>
      </div>
      {kind !== 'arena' && (
        <div className="bar">
          <label className="field grow">Link<input className="input" value={f.link} onChange={set('link')} placeholder="https://" /></label>
          {kind === 'event' && <label className="field" style={{ width: 110 }}>Players<input className="input" inputMode="numeric" value={f.players} onChange={set('players')} /></label>}
        </div>
      )}
      {kind === 'read' && <label className="field">Main point<input className="input" value={f.note} onChange={set('note')} maxLength={300} placeholder="What it says, in a line" /></label>}
      <div className="col" style={{ gap: 6 }} onPaste={onPaste}>
        <label className="field">{kind === 'read' ? 'Shares it gives (if any)' : 'Decks and shares'}
          <textarea className="textarea mg-paste" value={text} onChange={(e) => setText(e.target.value)} placeholder={'Azorius Momo  14.2%\n4c Control  11.0%\nor counts: Boros Pixie 4'} rows={5} />
        </label>
        {image ? (
          <div className="bar" style={{ alignItems: 'flex-start' }}>
            <img src={image} alt="Pasted screenshot" className="mg-shot" />
            <div className="col" style={{ gap: 6 }}>
              <button className="btn small primary" disabled={!canRead || busy} onClick={read}>{busy ? 'Reading…' : 'Read the numbers'}</button>
              <button className="link small" onClick={() => setImage('')}>Remove</button>
            </div>
          </div>
        ) : (
          <div className="small muted">Or paste a screenshot here, or <button className="link small" onClick={() => file.current?.click()}>choose one</button>{r && !canRead ? '. Reading screenshots is not available now.' : ', and we’ll read the numbers.'}</div>
        )}
        <input ref={file} type="file" accept="image/png,image/jpeg,image/gif,image/webp" hidden onChange={(e) => { const x = e.target.files?.[0]; if (x) takeImage(x); e.target.value = ''; }} />
      </div>
      {rows.length > 0 && (
        <div className="col" style={{ gap: 6 }}>
          <div className="mg-label">Check the names</div>
          <table className="t mg-check">
            <thead><tr><th>As written</th><th>Our deck</th><th className="num">{rows.some((x) => x.share !== undefined) ? 'Share' : 'Count'}</th></tr></thead>
            <tbody>
              {rows.map((x) => {
                const g = guessed[x.name];
                const v = valueOf(x.name);
                return (
                  <tr key={x.name}>
                    <td>{x.name}</td>
                    <td>
                      <select className="select mg-pick" value={v} aria-label={`Our deck for ${x.name}`} onChange={(e) => setPicks((p) => ({ ...p, [x.name]: e.target.value }))}>
                        <option value="">Leave for later</option>
                        {decks.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
                        <option value={OTHER}>Count as other</option>
                      </select>
                      {!(x.name in picks) && g && g.how === 'set' && <span className="small muted"> remembered</span>}
                    </td>
                    <td className="num">{x.share !== undefined ? share(x.share) : x.count}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <div className="small muted">A name you match here is remembered for this site, so next time it fills in.{sum > 1.005 ? ` These add up to ${share(sum)}.` : ''}</div>
        </div>
      )}
      {err && <div className="bad">{err}</div>}
      <div className="bar">
        <div className="grow" />
        <button className="btn ghost" onClick={onClose}>Cancel</button>
        <button className="btn primary" disabled={busy || !f.title.trim() || (kind !== 'read' && !rows.length)} onClick={save}>Save</button>
      </div>
    </Modal>
  );
}

// ---------- Deck names ----------

interface NamesView {
  decks: { deckId: string; name: string; focus: boolean; names: Partial<Record<NameSite, string[]>> }[];
  unmatched: Unmatched[];
  other: { site: NameSite; label: string }[];
  hand: string[];
}
const SITES: NameSite[] = ['mtgo', 'goldfish', 'arena', 'other'];

function DeckNames({ format }: { format: string }) {
  const v = useApi<NamesView>(`/metagame/names?format=${format}`);
  const decks = useApi<DeckSummary[]>('/decks');
  const [making, setMaking] = useState<Unmatched | null>(null);
  const toast = useToast();
  const ours = (decks.data ?? []).filter((d) => d.format === format && !d.archived).sort((a, b) => a.name.localeCompare(b.name));
  const put = async (body: object) => {
    try { await api('/metagame/names', { method: 'PUT', body: { format, ...body } }); v.reload(); } catch (e: any) { toast(e.message); }
  };
  const hand = new Set(v.data?.hand ?? []);
  const label = FORMATS.find(([k]) => k === format)?.[1] ?? format;
  return (
    <>
      <div className="bar">
        <a href="#/metagame" className="small">Metagame</a>
      </div>
      <div className="bar"><h1>Deck names</h1><span className="muted">{label}</span></div>
      {v.error && <div className="card bad">{v.error}</div>}
      {v.data && (
        <>
          <div className="card mg-card">
            <table className="t mg-names">
              <thead><tr><th>Our deck</th>{SITES.map((s) => <th key={s}>{s === 'other' ? 'Other names' : SITE_LABEL[s]}</th>)}</tr></thead>
              <tbody>
                {[...v.data.decks].sort((a, b) => a.name.localeCompare(b.name)).map((d) => (
                  <tr key={d.deckId}>
                    <td><a href={`#/metagame/${d.deckId}`}>{d.name}</a>{d.focus && <span className="focus-dot" role="img" aria-label="Focus deck" title="Focus deck" />}</td>
                    {SITES.map((s) => (
                      <td key={s}>
                        {(d.names[s] ?? []).map((n) => (
                          <div key={n} className={n.toLowerCase() === d.name.toLowerCase() ? 'muted' : 'mg-diff'}>
                            {n}
                            {hand.has(`${s}:${n}`) && <Hint tip="Matched by hand. Click to undo."><button className="link small mg-x" aria-label={`Unmatch ${n}`} onClick={() => put({ site: s, label: n, clear: true })}>×</button></Hint>}
                          </div>
                        ))}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
            <div className="small muted mg-foot">One deck can take two names from the same site, and their shares add up.</div>
          </div>
          <div className="card col mg-card">
            <h3>Not matched</h3>
            {v.data.unmatched.length === 0 ? <div className="small muted">Every name is matched.</div> : (
              <table className="t mg-unmatched">
                <thead><tr><th>Name</th><th>Where</th><th className="num">Share</th><th>Our deck</th></tr></thead>
                <tbody>
                  {v.data.unmatched.map((u) => (
                    <tr key={`${u.site}:${u.label}`}>
                      <td>{u.label}</td>
                      <td className="muted">{u.where}</td>
                      <td className="num">{share(u.share)}</td>
                      <td>
                        <select className="select mg-pick" value="" aria-label={`Our deck for ${u.label}`} onChange={(e) => {
                          const x = e.target.value;
                          if (x === '__new') setMaking(u);
                          else if (x === OTHER) put({ site: u.site, label: u.label, other: true });
                          else if (x) put({ site: u.site, label: u.label, deckId: x });
                        }}>
                          <option value="">Pick a deck</option>
                          {ours.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
                          <option value="__new">Make a deck</option>
                          <option value={OTHER}>Count as other</option>
                        </select>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {v.data.other.length > 0 && (
              <div className="small muted">
                Counted as other: {v.data.other.map((o, i) => (
                  <Fragment key={`${o.site}:${o.label}`}>{i > 0 && ', '}{o.label} ({SITE_LABEL[o.site]}) <button className="link small" onClick={() => put({ site: o.site, label: o.label, clear: true })}>undo</button></Fragment>
                ))}
              </div>
            )}
          </div>
        </>
      )}
      {making && (
        <ImportModal fresh={{ name: making.label, format }} onClose={() => setMaking(null)} onDone={async (deckId) => {
          const u = making;
          setMaking(null);
          await put({ site: u.site, label: u.label, deckId });
          decks.reload();
        }} />
      )}
    </>
  );
}
