import { useEffect, useMemo, useState } from 'react';
import { api } from '../api.ts';
import { exportArena } from '../../shared/decklist.ts';
import { phaseSetupUrl, playableInPhase } from '../../shared/phase.ts';
import { fmtDate, go, Modal, useApi, useDebounced, useToast } from '../ui.tsx';
import type { CardInfo, DeckDetail, DeckSummary, Entry, Issue } from '../types.ts';

export function DecksPage({ id }: { id?: string }) {
  const decks = useApi<DeckSummary[]>('/decks');
  const [q, setQ] = useState('');
  const [importing, setImporting] = useState(false);
  const list = (decks.data ?? []).filter((d) => !d.archived && d.name.toLowerCase().includes(q.toLowerCase()));
  const selected = id ?? list[0]?.id;

  return (
    <>
      <div className="bar">
        <h1>Decks</h1>
        <div className="grow" />
        <input className="input" aria-label="Search decks" placeholder="Search" value={q} onChange={(e) => setQ(e.target.value)} style={{ width: 220 }} />
        <button className="btn primary" onClick={() => setImporting(true)}>Import</button>
      </div>
      {decks.data && decks.data.length === 0 ? (
        <div className="card empty">No decks yet. Import a list from Arena or MTGO.</div>
      ) : (
        <div className="row">
          <nav className="list" aria-label="Decks">
            {list.filter((d) => d.kind === 'ours').map((d) => <DeckLink key={d.id} d={d} on={d.id === selected} />)}
            {list.some((d) => d.kind === 'gauntlet') && <div className="group">Gauntlet</div>}
            {list.filter((d) => d.kind === 'gauntlet').map((d) => <DeckLink key={d.id} d={d} on={d.id === selected} />)}
          </nav>
          {selected && <DeckView key={selected} id={selected} onChange={decks.reload} />}
        </div>
      )}
      {importing && <ImportModal onClose={() => setImporting(false)} onDone={(newId) => { setImporting(false); decks.reload(); go('decks', newId); }} />}
    </>
  );
}

function DeckLink({ d, on }: { d: DeckSummary; on: boolean }) {
  return (
    <a href={`#/decks/${d.id}`} className={on ? 'on' : ''} style={{ flexDirection: 'column', gap: 2 }}>
      <span style={{ display: 'flex', justifyContent: 'space-between' }}>{d.name}<span className="muted" style={{ fontWeight: 400 }}>{d.latest ? `v${d.latest.number}` : ''}</span></span>
      {!!d.latest?.errors && <span className="small bad" style={{ fontWeight: 400 }}>Not legal</span>}
    </a>
  );
}

const isLand = (c?: CardInfo) => !!c?.typeLine.split(' // ')[0].includes('Land');
function sortEntries(es: Entry[], cards: Record<string, CardInfo>) {
  return [...es].sort((a, b) => {
    const ca = cards[a.name], cb = cards[b.name];
    return Number(isLand(ca)) - Number(isLand(cb)) || (ca?.cmc ?? 99) - (cb?.cmc ?? 99) || a.name.localeCompare(b.name);
  });
}
const cost = (c?: CardInfo) => (c?.manaCost ?? '').replace(/[{}]/g, '').replace(/\/\/.*$/, '').trim();

function DeckView({ id, onChange }: { id: string; onChange: () => void }) {
  const { data, reload, error } = useApi<DeckDetail>(`/decks/${id}`);
  const [vn, setVn] = useState<number | null>(null);
  const [editing, setEditing] = useState(false);
  const [exporting, setExporting] = useState(false);
  // The game client's address, once the workspace knows it (GAME_URL).
  const game = useApi<{ game?: string | null }>('/meta').data?.game;
  if (error) return <div className="card bad">{error}</div>;
  if (!data) return null;
  if (!data.versions.length) return <NoList data={data} onChange={() => { reload(); onChange(); }} />;
  const latest = data.versions.at(-1)!;
  const v = data.versions.find((x) => x.number === vn) ?? latest;
  const errors = v.issues.filter((i) => i.level === 'error');
  const latestGuide = data.guides.filter((g) => g.deckVersionId === latest.id);
  const olderGuide = data.guides.find((g) => g.deckVersionId !== latest.id);
  const versionOf = (vid: string) => data.versions.find((x) => x.id === vid)?.number;

  return (
    <section className="card col" style={{ flex: '999 1 520px', gap: 20 }} aria-label={data.deck.name}>
      <div className="bar" style={{ gap: 8 }}>
        <h2 style={{ marginRight: 8 }}>{data.deck.name}</h2>
        {data.versions.slice(-6).map((x) => (
          <button key={x.id} className={`btn small ${x.number === v.number ? '' : 'ghost'}`} style={x.number === v.number ? { background: '#EEEDE8', border: 'none', fontWeight: 600 } : { color: 'var(--muted)' }} onClick={() => setVn(x.number)}>v{x.number}</button>
        ))}
        <div className="grow" />
        {game && v.id === latest.id && playableInPhase(data.deck, true) && <a className="btn small" style={{ display: 'inline-flex', alignItems: 'center', textDecoration: 'none', color: 'inherit' }} href={phaseSetupUrl(game, data.deck)} target="_blank" rel="noreferrer">Play</a>}
        <button className="btn small" onClick={() => setExporting(true)}>Export</button>
        <button className="btn small" onClick={() => setEditing(true)}>Edit</button>
      </div>
      {v.diff.length > 0 && (
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px 16px' }}>
          {v.diff.map((d) => (
            <span key={d.zone + d.name} className={d.after > d.before ? 'good' : 'warn'}>
              {d.after > d.before ? '+' : '−'}{Math.abs(d.after - d.before)} {d.name}{d.zone === 'side' ? ' (side)' : ''}
            </span>
          ))}
        </div>
      )}
      {v.notes && <div className="muted">{v.notes}</div>}
      {errors.map((i) => <div key={i.message} className="bad">{i.message}</div>)}
      {v.id === latest.id && !latestGuide.length && olderGuide && <div className="warn">Sideboard guide is for v{versionOf(olderGuide.deckVersionId)}.</div>}
      <div className="row" style={{ gap: 32 }}>
        <CardTable title="Main" n={v.mainCount} entries={sortEntries(v.main, data.cards)} cards={data.cards} />
        <CardTable title="Sideboard" n={v.sideCount} entries={sortEntries(v.side, data.cards)} cards={data.cards} />
      </div>
      {data.deck.kind === 'ours' && <CardNotes deckId={data.deck.id} />}
      {editing && <ImportModal deck={data} onClose={() => setEditing(false)} onDone={() => { setEditing(false); setVn(null); reload(); onChange(); }} />}
      {exporting && <ExportModal versionId={v.id} onClose={() => setExporting(false)} />}
    </section>
  );
}

function CardTable({ title, n, entries, cards }: { title: string; n: number; entries: Entry[]; cards: Record<string, CardInfo> }) {
  return (
    <div style={{ flex: '1 1 260px', minWidth: 0 }}>
      <table className="t" aria-label={title}>
        <thead><tr><th style={{ width: '12%' }}>{n}</th><th>{title}</th><th style={{ width: '20%' }} /></tr></thead>
        <tbody>
          {entries.map((e) => (
            <tr key={e.name}>
              <td>{e.qty}</td>
              <td title={cards[e.name]?.typeLine}>{cards[e.name] ? e.name : <span className="bad">{e.name}</span>}</td>
              <td className="muted">{cost(cards[e.name])}</td>
            </tr>
          ))}
        </tbody>
      </table>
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

interface Preview { mainCount: number; sideCount: number; unknown: string[]; unreadable: string[]; issues: Issue[] }

/** New deck, or a new version of `deck` when given. */
export function ImportModal({ deck, onClose, onDone }: { deck?: DeckDetail; onClose: () => void; onDone: (deckId: string) => void }) {
  const latest = deck?.versions.at(-1);
  const [name, setName] = useState(deck?.deck.name ?? '');
  const [kind, setKind] = useState<'ours' | 'gauntlet'>(deck?.deck.kind ?? 'ours');
  const [share, setShare] = useState(deck?.deck.fieldShare !== undefined ? String(Math.round(deck.deck.fieldShare * 100)) : '');
  const [text, setText] = useState(latest ? exportArena(latest) : '');
  const [notes, setNotes] = useState('');
  const [preview, setPreview] = useState<Preview | null>(null);
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const debounced = useDebounced(text, 350);
  const format = deck?.deck.format ?? 'standard';
  useEffect(() => {
    if (!debounced.trim()) { setPreview(null); return; }
    api<Preview>('/parse', { body: { text: debounced, format } }).then(setPreview).catch(() => setPreview(null));
  }, [debounced, format]);
  const unchanged = useMemo(() => !!latest && text === exportArena(latest), [latest, text]);

  const save = async () => {
    setBusy(true); setErr('');
    try {
      const fieldShare = share.trim() === '' ? null : Number(share) / 100;
      if (deck) {
        const meta: Record<string, unknown> = {};
        if (name !== deck.deck.name) meta.name = name;
        if (kind !== deck.deck.kind) meta.kind = kind;
        if ((fieldShare ?? undefined) !== deck.deck.fieldShare) meta.fieldShare = fieldShare;
        if (Object.keys(meta).length) await api(`/decks/${deck.deck.id}`, { method: 'PATCH', body: meta });
        if (!unchanged) await api(`/decks/${deck.deck.id}/versions`, { body: { text, notes } });
        toast(unchanged ? 'Saved' : `Saved v${(latest?.number ?? 0) + 1}`);
        onDone(deck.deck.id);
      } else {
        const r = await api<{ deck: { id: string } }>('/decks', { body: { name, kind, text, notes, fieldShare: fieldShare ?? undefined } });
        onDone(r.deck.id);
      }
    } catch (e: any) { setErr(e.message); } finally { setBusy(false); }
  };
  const errors = preview?.issues.filter((i) => i.level === 'error' && !preview.unknown.some((u) => i.message.includes(`"${u}"`))) ?? [];

  return (
    <Modal title={deck ? `Edit ${deck.deck.name}` : 'Import deck'} onClose={onClose}>
      <div className="bar">
        <label className="field grow">Name<input className="input" value={name} onChange={(e) => setName(e.target.value)} autoFocus={!deck} /></label>
        <label className="field">Type<select className="select" value={kind} onChange={(e) => setKind(e.target.value as 'ours' | 'gauntlet')}><option value="ours">Ours</option><option value="gauntlet">Gauntlet</option></select></label>
        {kind === 'gauntlet' && <label className="field" style={{ width: 110 }}>Field share %<input className="input" inputMode="decimal" value={share} onChange={(e) => setShare(e.target.value)} /></label>}
      </div>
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
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" disabled={busy || !name.trim() || !text.trim()} onClick={save}>Save</button></div>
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
