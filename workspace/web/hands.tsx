/**
 * Mulligan practice on a deck's Hands tab (shared/hands.ts): deal sevens and keep or mulligan,
 * add hands seen in real games, look back over them, show examples in the sideboard guide,
 * and ask teammates what they would do on the Review page.
 */
import { useEffect, useMemo, useState } from 'react';
import { api } from './api.ts';
import { imageUrl } from './decklist.tsx';
import { go, Modal, useApi, useToast } from './ui.tsx';
import { useMe } from './auth.tsx';
import { applyBranch, type GuideBranch } from '../shared/guide.ts';
import { dealSeven, handFitsBranch, handStats, keptSize, MAX_MULLIGANS, missingFrom, SUGGESTED_TAGS, type Hand, type HandStatRow } from '../shared/hands.ts';
import type { CardInfo, DeckDetail, DeckSummary, Entry, VersionView } from './types.ts';

type Cards = Record<string, CardInfo>;
type Side = 'play' | 'draw';

const random = () => crypto.getRandomValues(new Uint32Array(1))[0] / 2 ** 32;
const isLandIn = (cards: Cards) => (n: string) => /\bLand\b/.test((cards[n]?.typeLine ?? '').split(' // ')[0]);
const plural = (n: number, one: string, many = one + 's') => `${n} ${n === 1 ? one : many}`;
const times = (n: number) => (n === 1 ? 'once' : n === 2 ? 'twice' : `${n} times`);
const pct = (a: number, b: number) => (b ? `${Math.round((100 * a) / b)}%` : '–');

export const opponentLabel = (o: string) => (!o.trim() || o.trim().toLowerCase() === 'unknown' ? 'Unknown opponent' : `vs ${o}`);
export const whereLabel = (h: Pick<Hand, 'opponent' | 'side' | 'game' | 'source'>) =>
  `${opponentLabel(h.opponent)}, ${h.side === 'play' ? 'on the play' : 'on the draw'}${h.game > 1 ? (h.source === 'dealt' ? ', after sideboarding' : `, game ${h.game}`) : ''}`;

/** "Kept seven", "Mulliganed twice, kept 5 · Troll on the bottom", "Mulliganed". */
export function resultLine(h: Pick<Hand, 'mulligans' | 'seen' | 'kept' | 'bottom'>) {
  const before = h.mulligans + h.seen.length - 1;
  if (!h.kept) return before ? `Mulliganed a ${keptSize(h)}` : 'Mulliganed';
  const base = before ? `Mulliganed ${times(before)}, kept ${keptSize(h)}` : 'Kept seven';
  return h.bottom.length ? `${base} · ${h.bottom.join(', ')} on the bottom` : base;
}

// ---------- cards ----------

function CardImg({ name, cards, size = 122, out, mark, onClick }: { name: string; cards: Cards; size?: number; out?: boolean; mark?: string; onClick?: () => void }) {
  const src = imageUrl(cards[name]);
  const face = src
    ? <img src={src} alt={name} title={name} />
    : <span className="noimg" style={{ fontSize: size < 60 ? 9 : 12 }}>{name}</span>;
  const cls = `hcard${onClick ? ' pickable' : ''}${out ? ' out' : ''}`;
  return onClick
    ? <button type="button" className={cls} onClick={onClick} aria-pressed={!!out} aria-label={name}>{face}{mark && <span className="mark"><span>{mark}</span></span>}</button>
    : <span className={cls}>{face}{mark && <span className="mark"><span>{mark}</span></span>}</span>;
}

function Seven({ cards, names, size, bottom, onPick }: { cards: Cards; names: string[]; size?: number; bottom?: number[]; onPick?: (i: number) => void }) {
  return (
    <div className={`hand${size && size < 60 ? ' mini' : ''}`} style={{ gridTemplateColumns: `repeat(7, minmax(0, ${size ?? 122}px))` }}>
      {names.map((n, i) => <CardImg key={i} name={n} cards={cards} size={size} out={bottom?.includes(i)} mark={bottom?.includes(i) ? 'Bottom' : undefined} onClick={onPick && (() => onPick(i))} />)}
    </div>
  );
}

function Segs<T extends string | number>({ value, options, onChange, label }: { value: T | undefined; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="segs" role="group" aria-label={label}>
      {options.map(([v, l]) => <button key={String(v)} type="button" className={`btn small ${value === v ? 'on' : ''}`} aria-pressed={value === v} onClick={() => onChange(v)}>{l}</button>)}
    </div>
  );
}

/** Decks of the same format, as opponents, most played first. */
function useOpponents(format: string) {
  const decks = useApi<DeckSummary[]>('/decks').data ?? [];
  return decks.filter((d) => !d.archived && (d.format ?? 'standard') === format).sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0) || a.name.localeCompare(b.name)).map((d) => d.name);
}

function OpponentSelect({ value, onChange, options }: { value: string; onChange: (v: string) => void; options: string[] }) {
  const list = options.some((o) => o.toLowerCase() === value.toLowerCase()) || value === 'unknown' ? options : [value, ...options];
  return (
    <select className="select" aria-label="Opponent" value={value} onChange={(e) => onChange(e.target.value)} style={{ height: 32 }}>
      <option value="unknown">Unknown opponent</option>
      {list.map((o) => <option key={o} value={o}>vs {o}</option>)}
    </select>
  );
}

// ---------- the tab ----------

interface HandList { hands: Hand[]; cards: Cards }

export function HandsTab({ data, v }: { data: DeckDetail; v: VersionView }) {
  const [view, setView] = useState<'deal' | 'all'>('deal');
  const [adding, setAdding] = useState(false);
  const list = useApi<HandList>(`/decks/${data.deck.id}/hands`);
  const cards = useMemo(() => ({ ...list.data?.cards, ...data.cards }), [list.data, data.cards]);
  const opponents = useOpponents(data.deck.format ?? 'standard');
  const knownTags = useMemo(() => [...new Set([...SUGGESTED_TAGS, ...(list.data?.hands ?? []).flatMap((h) => h.tags)])], [list.data]);
  const n = list.data?.hands.length ?? 0;
  const notes = useApi<{ text: string; by?: string; updatedAt?: string }>(`/decks/${data.deck.id}/mulligan-notes`);
  const [editingNotes, setEditingNotes] = useState(false);
  const add = <>
    {notes.data && !notes.data.text && !editingNotes && <button className="btn small ghost" onClick={() => setEditingNotes(true)}>Mulligan notes</button>}
    <button className="btn small" onClick={() => setAdding(true)}>Add a hand</button>
  </>;
  return (
    <div className="col" style={{ gap: 16 }}>
      {notes.data && (notes.data.text || editingNotes) && (
        <DeckNotes deckId={data.deck.id} notes={notes.data} editing={editingNotes} setEditing={setEditingNotes} onSaved={(x) => notes.setData(x)} />
      )}
      {view === 'deal'
        ? <Deal v={v} cards={cards} opponents={opponents} knownTags={knownTags} onSaved={list.reload}
            extra={<>{add}<button className="btn small ghost" onClick={() => setView('all')}>All hands{n ? ` (${n})` : ''}</button></>} />
        : <AllHands hands={list.data?.hands ?? []} cards={cards} knownTags={knownTags} onChange={list.reload}
            extra={<><button className="btn small" onClick={() => setView('deal')}>Deal hands</button>{add}</>} />}
      {adding && <AddHand v={v} cards={cards} opponents={opponents} knownTags={knownTags} onClose={() => setAdding(false)} onSaved={() => { setAdding(false); list.reload(); setView('all'); }} />}
    </div>
  );
}

/** The deck's own notes on how to mulligan it, for every version. */
function DeckNotes({ deckId, notes, editing, setEditing, onSaved }: { deckId: string; notes: { text: string; by?: string; updatedAt?: string }; editing: boolean; setEditing: (on: boolean) => void; onSaved: (n: { text: string; by?: string; updatedAt?: string }) => void }) {
  const toast = useToast();
  const [text, setText] = useState(notes.text);
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    try { onSaved(await api(`/decks/${deckId}/mulligan-notes`, { method: 'PUT', body: { text } })); setEditing(false); } catch (e: any) { toast(e.message); } finally { setBusy(false); }
  };
  if (!editing) {
    return (
      <div className="col" style={{ gap: 4, border: '1px solid var(--line)', borderRadius: 10, padding: '12px 14px' }}>
        <div className="bar" style={{ gap: 8 }}>
          <strong className="small">Mulligan notes</strong>
          <span className="small muted">{[notes.by, notes.updatedAt && new Date(notes.updatedAt).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })].filter(Boolean).join(' · ')}</span>
          <div className="grow" />
          <button className="btn small ghost" onClick={() => { setText(notes.text); setEditing(true); }}>Edit</button>
        </div>
        <div style={{ whiteSpace: 'pre-wrap', fontSize: 14 }}>{notes.text}</div>
      </div>
    );
  }
  return (
    <div className="col" style={{ gap: 8 }}>
      <textarea className="textarea" rows={5} aria-label="Mulligan notes" placeholder="How to mulligan this deck: what a keep needs, what to ship, matchups that change it" value={text} onChange={(e) => setText(e.target.value)} autoFocus style={{ fontFamily: 'inherit', fontSize: 14 }} />
      <div className="bar" style={{ gap: 8 }}><div className="grow" /><button className="btn small" onClick={() => setEditing(false)}>Cancel</button><button className="btn small primary" disabled={busy || text.trim() === notes.text} onClick={save}>Save</button></div>
    </div>
  );
}

// ---------- dealing ----------

interface DealDeck { cards: string[]; plan: { ins: Entry[]; outs: Entry[] } | null }

function Deal({ v, cards, opponents, knownTags, onSaved, extra }: { v: VersionView; cards: Cards; opponents: string[]; knownTags: string[]; onSaved: () => void; extra: React.ReactNode }) {
  const [opp, setOpp] = useState('unknown');
  const [side, setSide] = useState<Side>('play');
  const [game, setGame] = useState<1 | 2>(1);
  const deal = useApi<DealDeck>(`/versions/${v.id}/deal?opponent=${encodeURIComponent(opp)}&side=${side}&game=${game}`);
  const [seen, setSeen] = useState<string[][]>([]);
  const [bottoming, setBottoming] = useState(false);
  const [bottom, setBottom] = useState<number[]>([]);
  const [saved, setSaved] = useState<Hand | null>(null);
  const [busy, setBusy] = useState(false);
  const deck = deal.data?.cards;
  const fresh = () => { setSaveError(''); setSaved(null); setBottoming(false); setBottom([]); setSeen(deck && deck.length >= 7 ? [dealSeven(deck, random)] : []); };
  // A new deck (another version, or another plan after sideboarding) starts a new hand.
  const deckKey = deck?.join('|');
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => { if (!saved) fresh(); }, [deckKey]);

  const mulls = seen.length - 1;
  const seven = seen.at(-1) ?? [];
  const lands = seven.filter(isLandIn(cards)).length;
  const [saveError, setSaveError] = useState('');
  const save = async (bottomNames: string[]) => {
    setBusy(true); setSaveError('');
    try {
      const h = await api<Hand>('/hands', { body: { versionId: v.id, opponent: opp, side, game, mulligans: 0, seen, kept: true, bottom: bottomNames, source: 'dealt' } });
      setSaved(h); setBottoming(false); onSaved();
    } catch (e: any) { setSaveError(e.message); } finally { setBusy(false); }
  };
  const keep = () => (mulls ? setBottoming(true) : save([]));
  const mulligan = () => { if (deck && mulls < MAX_MULLIGANS) setSeen([...seen, dealSeven(deck, random)]); };
  const pick = (i: number) => setBottom((b) => (b.includes(i) ? b.filter((x) => x !== i) : b.length < mulls ? [...b, i] : b));
  const plan = deal.data?.plan;
  const swaps = plan && [...plan.ins.map((e) => `+${e.qty} ${e.name}`), ...plan.outs.map((e) => `−${e.qty} ${e.name}`)].join(', ');

  return (
    <>
      <div className="bar" style={{ gap: 8 }}>
        <OpponentSelect value={opp} onChange={setOpp} options={opponents} />
        <Segs label="Play or draw" value={side} onChange={setSide} options={[['play', 'Play'], ['draw', 'Draw']]} />
        <Segs label="Game" value={game} onChange={setGame} options={[[1, 'Game 1'], [2, 'Games 2–3']]} />
        <div className="grow" />
        {extra}
      </div>
      {game > 1 && deal.data && <div className="small muted">{swaps ? `After the guide's swaps: ${swaps}` : `The guide has no plan for ${opponentLabel(opp).replace(/^vs /, '')}, so this is the main deck.`}</div>}
      {deal.error && <div className="bad">{deal.error}</div>}
      {deck && deck.length < 7 && <div className="muted">This list has fewer than seven cards.</div>}
      {seven.length === 7 && (
        <>
          <div className="bar" style={{ gap: 12, alignItems: 'baseline' }}>
            <strong>{saved ? resultLine(saved) : mulls ? `Mulligan ${mulls}: keep ${7 - mulls}` : 'Seven cards'}</strong>
            {!saved && <span className="small muted">{plural(lands, 'land')}</span>}
          </div>
          <Seven cards={cards} names={seven} bottom={saved ? saved.bottom.length ? seven.map((n, i) => i).filter((i) => bottomIndexes(seven, saved.bottom).includes(i)) : [] : bottom} onPick={bottoming ? pick : undefined} />
          {!saved && !bottoming && (
            <div className="bar" style={{ gap: 8 }}>
              <button className="btn primary" style={{ minWidth: 110 }} disabled={busy} onClick={keep}>Keep</button>
              <button className="btn" style={{ minWidth: 110 }} disabled={busy || mulls >= MAX_MULLIGANS} onClick={mulligan}>Mulligan</button>
            </div>
          )}
          {bottoming && (
            <div className="bar" style={{ gap: 12 }}>
              <span>Pick {mulls === 1 ? 'a card' : `${mulls} cards`} to put on the bottom</span>
              <button className="btn primary" disabled={busy || bottom.length !== mulls} onClick={() => save(bottom.map((i) => seven[i]))}>Done</button>
            </div>
          )}
          {!saved && saveError && <div className="bad small" role="alert">{saveError} Your hand is still here.</div>}
          {saved && <HandPanel key={saved.id} hand={saved} cards={cards} knownTags={knownTags} onChange={(h) => { setSaved(h); onSaved(); }} onDelete={() => { onSaved(); fresh(); }} next={fresh} />}
        </>
      )}
    </>
  );
}

/** Positions in a seven of the named bottom cards, one position per copy. */
function bottomIndexes(seven: string[], bottom: string[]) {
  const left = [...bottom];
  return seven.flatMap((n, i) => { const j = left.indexOf(n); if (j < 0) return []; left.splice(j, 1); return [i]; });
}

// ---------- one hand: note, tags, guide, team ----------

function HandPanel({ hand, cards, knownTags, onChange, onDelete, next }: { hand: Hand; cards: Cards; knownTags: string[]; onChange: (h: Hand) => void; onDelete: () => void; next?: () => void }) {
  const toast = useToast();
  const me = useMe();
  const [note, setNote] = useState(hand.note);
  const [newTag, setNewTag] = useState('');
  const [confirm, setConfirm] = useState(false);
  const patch = async (body: Partial<Hand>) => {
    try { onChange(await api<Hand>(`/hands/${hand.id}`, { method: 'PATCH', body })); } catch (e: any) { toast(e.message); }
  };
  const tags = [...new Set([...knownTags, ...hand.tags])];
  const toggleTag = (t: string) => patch({ tags: hand.tags.includes(t) ? hand.tags.filter((x) => x !== t) : [...hand.tags, t] });
  const remove = async () => {
    if (!confirm) { setConfirm(true); return; }
    try { await api(`/hands/${hand.id}`, { method: 'DELETE' }); onDelete(); } catch (e: any) { toast(e.message); }
  };
  const canDelete = !hand.player || hand.player === me?.name || !!me?.admin || !!me?.legacy;
  const answers = hand.answers ?? [];
  const keeps = answers.filter((a) => a.kept).length;
  return (
    <div className="col" style={{ gap: 12, borderTop: '1px solid var(--line)', paddingTop: 16 }}>
      {hand.seen.length > 1 && (
        <div className="col" style={{ gap: 6 }}>
          {hand.seen.slice(0, -1).map((s, i) => (
            <div key={i} className="bar" style={{ gap: 8 }}><span className="small muted" style={{ width: 90 }}>Mulliganed</span><Seven cards={cards} names={s} size={44} /></div>
          ))}
        </div>
      )}
      <label className="field">Note
        <textarea className="textarea" rows={2} placeholder="Why keep or mulligan" value={note} onChange={(e) => setNote(e.target.value)} onBlur={() => note !== hand.note && patch({ note })} style={{ fontFamily: 'inherit', fontSize: 14 }} />
      </label>
      <div className="bar" style={{ gap: 6 }}>
        {tags.map((t) => <button key={t} type="button" className={`tag ${hand.tags.includes(t) ? 'on' : ''}`} aria-pressed={hand.tags.includes(t)} onClick={() => toggleTag(t)}>{t}</button>)}
        <input className="tag" style={{ width: 110, borderStyle: 'dashed', cursor: 'text' }} aria-label="New tag" placeholder="New tag" value={newTag} maxLength={40}
          onChange={(e) => setNewTag(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter' && newTag.trim()) { patch({ tags: [...hand.tags, newTag.trim()] }); setNewTag(''); } }} />
      </div>
      {hand.source !== 'dealt' && (
        <Segs label="Result" value={hand.won === undefined ? undefined : hand.won ? 'won' : 'lost'} onChange={(r) => patch({ won: (hand.won === (r === 'won') ? null : r === 'won') as boolean })} options={[['won', 'Won the game'], ['lost', 'Lost']]} />
      )}
      <div className="bar" style={{ gap: 8 }}>
        <button className={`btn small ${hand.inGuide ? 'on' : ''}`} aria-pressed={!!hand.inGuide} onClick={() => patch({ inGuide: !hand.inGuide })}>{hand.inGuide ? 'In the guide' : 'Add to guide'}</button>
        <button className={`btn small ${hand.asked ? 'on' : ''}`} aria-pressed={!!hand.asked} onClick={() => patch({ asked: !hand.asked })}>{hand.asked ? 'Asked the team' : 'Ask the team'}</button>
        {answers.length > 0 && <span className="small muted">{keeps} keep, {answers.length - keeps} mulligan</span>}
        <div className="grow" />
        {canDelete && <button className="btn small ghost danger" onClick={remove} onBlur={() => setConfirm(false)}>{confirm ? 'Delete this hand' : 'Delete'}</button>}
        {next && <button className="btn primary" onClick={next}>Next hand</button>}
      </div>
    </div>
  );
}

// ---------- all hands ----------

const SOURCES: [Hand['source'], string][] = [['dealt', 'Dealt here'], ['added', 'Added from games'], ['game', 'Team games']];

function AllHands({ hands, cards, knownTags, onChange, extra }: { hands: Hand[]; cards: Cards; knownTags: string[]; onChange: () => void; extra: React.ReactNode }) {
  const [opp, setOpp] = useState('any');
  const [side, setSide] = useState('any');
  const [who, setWho] = useState('any');
  const [tag, setTag] = useState('any');
  const [srcs, setSrcs] = useState<Hand['source'][]>(['dealt', 'added', 'game']);
  const [laterOnly, setLaterOnly] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const key = (o: string) => (!o.trim() || o.trim().toLowerCase() === 'unknown' ? 'unknown' : o.trim().toLowerCase());
  const opps = [...new Map(hands.map((h) => [key(h.opponent), h.opponent])).entries()].sort(([a, x], [b, y]) => (a === 'unknown' ? 1 : 0) - (b === 'unknown' ? 1 : 0) || x.localeCompare(y));
  const players = [...new Set(hands.map((h) => h.player).filter(Boolean))] as string[];
  const tags = [...new Set(hands.flatMap((h) => h.tags))];
  const shown = hands.filter((h) => (opp === 'any' || key(h.opponent) === opp) && (side === 'any' || h.side === side) && (who === 'any' || h.player === who) && (tag === 'any' || h.tags.includes(tag)) && srcs.includes(h.source) && (!laterOnly || h.later));
  const laterCount = hands.filter((h) => h.later).length;
  const stats = handStats(shown, isLandIn(cards));
  const openHand = hands.find((h) => h.id === open);
  if (!hands.length) return <><div className="bar" style={{ gap: 8 }}><div className="grow" />{extra}</div><div className="empty">No hands yet. Deal some, or add one from a game.</div></>;
  return (
    <>
      <div className="bar" style={{ gap: 8 }}>
        {extra}
        <div className="grow" />
        <select className="select" style={{ height: 32 }} aria-label="Opponent" value={opp} onChange={(e) => setOpp(e.target.value)}>
          <option value="any">Any opponent</option>
          {opps.map(([k, o]) => <option key={k} value={k}>{opponentLabel(o)}</option>)}
        </select>
        <select className="select" style={{ height: 32 }} aria-label="Play or draw" value={side} onChange={(e) => setSide(e.target.value)}>
          <option value="any">Play or draw</option><option value="play">On the play</option><option value="draw">On the draw</option>
        </select>
        {players.length > 1 && (
          <select className="select" style={{ height: 32 }} aria-label="Who" value={who} onChange={(e) => setWho(e.target.value)}>
            <option value="any">Everyone</option>{players.map((p) => <option key={p} value={p}>{p}</option>)}
          </select>
        )}
        {tags.length > 0 && (
          <select className="select" style={{ height: 32 }} aria-label="Tag" value={tag} onChange={(e) => setTag(e.target.value)}>
            <option value="any">Any tag</option>{tags.map((t) => <option key={t} value={t}>{t}</option>)}
          </select>
        )}
      </div>
      <div className="bar" style={{ gap: 6 }}>
        {SOURCES.map(([s, label]) => <button key={s} type="button" className={`tag ${srcs.includes(s) ? 'on' : ''}`} aria-pressed={srcs.includes(s)} onClick={() => setSrcs(srcs.includes(s) ? srcs.filter((x) => x !== s) : [...srcs, s])}>{label}</button>)}
        {(laterCount > 0 || laterOnly) && <button type="button" className={`tag ${laterOnly ? 'on' : ''}`} aria-pressed={laterOnly} onClick={() => setLaterOnly(!laterOnly)}>Notes later ({laterCount})</button>}
      </div>
      <div className="row" style={{ gap: 32, alignItems: 'flex-start' }}>
        <StatTable title="Lands in the seven" rows={stats.byLands} keptLabel="Kept" bars />
        <StatTable title="Opponent" rows={stats.byOpponent} keptLabel="Kept 7" />
      </div>
      <div className="bar" style={{ borderTop: '1px solid var(--line)', paddingTop: 14 }}><strong>{plural(shown.length, 'hand')}</strong></div>
      <div className="col" style={{ gap: 0 }}>
        {shown.map((h) => (
          <button key={h.id} type="button" className="hand-row" onClick={() => setOpen(h.id)}>
            <Seven cards={cards} names={h.seen.at(-1)!} size={40} />
            <span className="col" style={{ gap: 3, flex: '1 1 240px', minWidth: 0 }}>
              <span className="bar" style={{ gap: 8, alignItems: 'baseline' }}>
                <strong className={h.kept ? '' : 'warn'}>{h.kept ? `Kept ${keptSize(h)}` : `Mulliganed ${keptSize(h)}`}</strong>
                <span>{whereLabel(h)}</span>
                <span className="small muted">{[h.player, new Date(h.createdAt).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }), h.source === 'added' ? 'from a game' : h.source === 'game' ? 'team game' : '', h.won === undefined ? '' : h.won ? 'won' : 'lost'].filter(Boolean).join(' · ')}</span>
              </span>
              {h.note ? <span className="small">{h.note}</span> : h.later && <span className="small warn">Notes later</span>}
              {(h.tags.length > 0 || h.inGuide || !!h.answers?.length) && (
                <span className="small muted">{[h.tags.join(', '), h.inGuide ? 'In the guide' : '', h.answers?.length ? `Team: ${h.answers.filter((a) => a.kept).length} keep, ${h.answers.filter((a) => !a.kept).length} mulligan` : ''].filter(Boolean).join(' · ')}</span>
              )}
            </span>
          </button>
        ))}
      </div>
      {openHand && (
        <Modal title={whereLabel(openHand)} onClose={() => setOpen(null)}>
          <div className="col" style={{ gap: 12, minWidth: 0 }}>
            <strong>{resultLine(openHand)}</strong>
            <Seven cards={cards} names={openHand.seen.at(-1)!} size={78} bottom={bottomIndexes(openHand.seen.at(-1)!, openHand.bottom)} />
            <HandPanel hand={openHand} cards={cards} knownTags={knownTags} onChange={onChange} onDelete={() => { setOpen(null); onChange(); }} />
          </div>
        </Modal>
      )}
    </>
  );
}

function StatTable({ title, rows, keptLabel, bars }: { title: string; rows: HandStatRow[]; keptLabel: string; bars?: boolean }) {
  const anyWon = rows.some((r) => r.results);
  return (
    <table className="t" style={{ flex: '1 1 300px', minWidth: 0 }}>
      <thead><tr><th style={{ whiteSpace: 'nowrap' }}>{title}</th><th style={{ textAlign: 'right' }}>Hands</th><th>{keptLabel}</th>{anyWon && <th style={{ textAlign: 'right' }}>Won</th>}</tr></thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.label}>
            <td>{r.label}</td>
            <td style={{ textAlign: 'right', fontVariantNumeric: 'tabular-nums' }}>{r.hands}</td>
            <td>
              <span className="bar" style={{ gap: 8, flexWrap: 'nowrap' }}>
                {bars && <span className="meter"><span style={{ width: r.openers ? `${(100 * r.kept) / r.openers}%` : 0 }} /></span>}
                <span className="small" style={{ fontVariantNumeric: 'tabular-nums' }}>{pct(r.kept, r.openers)}</span>
              </span>
            </td>
            {anyWon && <td className="small muted" style={{ textAlign: 'right', fontVariantNumeric: 'tabular-nums', whiteSpace: 'nowrap' }}>{r.results ? `${r.won} of ${r.results}` : ''}</td>}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

// ---------- adding a hand from a game ----------

function AddHand({ v, cards, opponents, knownTags, onClose, onSaved }: { v: VersionView; cards: Cards; opponents: string[]; knownTags: string[]; onClose: () => void; onSaved: () => void }) {
  const toast = useToast();
  const [opp, setOpp] = useState('unknown');
  const [side, setSide] = useState<Side>('play');
  const [game, setGame] = useState<1 | 2 | 3>(1);
  const [mulls, setMulls] = useState(0);
  const [hand, setHand] = useState<string[]>([]);
  const [bottom, setBottom] = useState<number[]>([]);
  const [kept, setKept] = useState(true);
  const [won, setWon] = useState<boolean | undefined>();
  const [note, setNote] = useState('');
  const [tags, setTags] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  // Game 1 is the main deck; after sideboarding any of the 75 can be in it.
  const pool = useMemo(() => {
    const m = new Map<string, number>();
    for (const e of game === 1 ? v.main : [...v.main, ...v.side]) m.set(e.name, (m.get(e.name) ?? 0) + e.qty);
    const land = isLandIn(cards);
    return [...m.entries()].map(([name, qty]) => ({ name, qty }))
      .sort((a, b) => Number(land(a.name)) - Number(land(b.name)) || (cards[a.name]?.cmc ?? 99) - (cards[b.name]?.cmc ?? 99) || a.name.localeCompare(b.name));
  }, [v, game, cards]);
  useEffect(() => { setHand((h) => h.filter((n) => pool.some((p) => p.name === n))); setBottom([]); }, [pool]);
  const full = hand.length === 7;
  const needBottom = kept ? mulls : 0;
  const ready = full && bottom.length === needBottom;
  const pick = (i: number) => {
    if (full && needBottom) setBottom((b) => (b.includes(i) ? b.filter((x) => x !== i) : b.length < needBottom ? [...b, i] : b));
    else { setHand(hand.filter((_, j) => j !== i)); setBottom([]); }
  };
  const save = async () => {
    setBusy(true);
    try {
      await api('/hands', { body: { versionId: v.id, opponent: opp, side, game, mulligans: mulls, seen: [hand], kept, bottom: kept ? bottom.map((i) => hand[i]) : [], source: 'added', won: won ?? null, note, tags } });
      onSaved();
    } catch (e: any) { toast(e.message); } finally { setBusy(false); }
  };
  return (
    <Modal title="Add a hand" onClose={onClose} wide>
      <div className="bar" style={{ gap: 8 }}>
        <OpponentSelect value={opp} onChange={setOpp} options={opponents} />
        <Segs label="Play or draw" value={side} onChange={setSide} options={[['play', 'Play'], ['draw', 'Draw']]} />
        <Segs label="Game" value={game} onChange={setGame} options={[[1, 'Game 1'], [2, 'Game 2'], [3, 'Game 3']]} />
        <select className="select" style={{ height: 32 }} aria-label="Mulligans before this hand" value={mulls} onChange={(e) => { setMulls(Number(e.target.value)); setBottom([]); }}>
          <option value={0}>Opening seven</option>
          {[1, 2, 3, 4].map((n) => <option key={n} value={n}>After {plural(n, 'mulligan')}</option>)}
        </select>
      </div>
      <div className="row" style={{ gap: 20, alignItems: 'flex-start' }}>
        <div className="col pool" role="list" aria-label="Cards in the list">
          {pool.map((p) => {
            const left = p.qty - hand.filter((n) => n === p.name).length;
            const off = left <= 0 || full;
            return (
              <button key={p.name} type="button" role="listitem" disabled={off} onClick={() => { setHand([...hand, p.name]); setBottom([]); }}>
                <span className="grow">{p.name}</span><span className="small muted">{left}</span>
              </button>
            );
          })}
        </div>
        <div className="col" style={{ flex: '999 1 420px', minWidth: 0, gap: 14 }}>
          <div className="bar" style={{ gap: 10, alignItems: 'baseline' }}>
            <strong>{hand.length} of 7</strong>
            <span className="small muted">{!full ? 'Click cards in the list to add them. Click a card here to take it out.' : needBottom ? `Click ${needBottom === 1 ? 'the card' : `the ${needBottom} cards`} you put on the bottom.` : ''}</span>
          </div>
          <div className="hand" style={{ gridTemplateColumns: 'repeat(7, minmax(0, 96px))' }}>
            {Array.from({ length: 7 }, (_, i) => hand[i]
              ? <CardImg key={i} name={hand[i]} cards={cards} size={96} out={bottom.includes(i)} mark={bottom.includes(i) ? 'Bottom' : undefined} onClick={() => pick(i)} />
              : <span key={i} className="slot" />)}
          </div>
          <div className="bar" style={{ gap: 8 }}>
            <Segs label="Decision" value={kept ? 'kept' : 'mull'} onChange={(x) => { setKept(x === 'kept'); setBottom([]); }} options={[['kept', 'Kept'], ['mull', 'Mulliganed']]} />
            <Segs label="Result" value={won === undefined ? undefined : won ? 'won' : 'lost'} onChange={(r) => setWon(won === (r === 'won') ? undefined : r === 'won')} options={[['won', 'Won the game'], ['lost', 'Lost']]} />
          </div>
          <textarea className="textarea" rows={3} aria-label="Note" placeholder="What you thought, and what happened" value={note} onChange={(e) => setNote(e.target.value)} style={{ fontFamily: 'inherit', fontSize: 14 }} />
          <div className="bar" style={{ gap: 6 }}>
            {knownTags.map((t) => <button key={t} type="button" className={`tag ${tags.includes(t) ? 'on' : ''}`} aria-pressed={tags.includes(t)} onClick={() => setTags(tags.includes(t) ? tags.filter((x) => x !== t) : [...tags, t])}>{t}</button>)}
          </div>
          <div className="bar"><div className="grow" /><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!ready || busy} onClick={save}>Save</button></div>
        </div>
      </div>
    </Modal>
  );
}

// ---------- sideboard guide examples ----------

/** How many example hands a guide has for a matchup. */
export function useGuideHands(deckId?: string): (b: GuideBranch) => number {
  const list = useApi<HandList>(deckId ? `/decks/${deckId}/hands` : null, [deckId]);
  return (b) => (b.opponent.trim() ? (list.data?.hands ?? []).filter((h) => h.inGuide && handFitsBranch(h, b)).length : 0);
}

/** Example hands for one guide matchup: hands marked for the guide with the same opponent and a side the plan covers. */
export function GuideHands({ deckId, branch, lists }: { deckId: string; branch: GuideBranch; lists: { main: Entry[]; side: Entry[] } }) {
  const list = useApi<HandList>(`/decks/${deckId}/hands`, [deckId]);
  const toast = useToast();
  const hands = (list.data?.hands ?? []).filter((h) => h.inGuide && handFitsBranch(h, branch));
  if (!list.data) return null;
  const planDeck = applyBranch(lists, branch);
  const unplug = async (h: Hand) => { try { await api(`/hands/${h.id}`, { method: 'PATCH', body: { inGuide: false } }); list.reload(); } catch (e: any) { toast(e.message); } };
  const groups: [string, Hand[], string][] = [['Keep', hands.filter((h) => h.kept), ''], ['Mulligan', hands.filter((h) => !h.kept), 'warn']];
  return (
    <div className="col" style={{ gap: 12, borderTop: '1px solid var(--line)', paddingTop: 14 }}>
      <strong>Hands</strong>
      {!hands.length && <div className="small muted">No example hands. Add them from the deck's Hands tab.</div>}
      {groups.filter(([, hs]) => hs.length).map(([title, hs, cls]) => (
        <div key={title} className="col" style={{ gap: 10 }}>
          <div className={`small ${cls}`} style={{ fontWeight: 600 }}>{title}</div>
          {hs.map((h) => {
            const seven = h.seen.at(-1)!;
            // Game 1 hands draw from the main deck; later games from this plan's deck.
            const gone = missingFrom(seven, h.game > 1 ? planDeck : lists.main);
            return (
              <div key={h.id} className="row" style={{ gap: 14, alignItems: 'flex-start' }}>
                <Seven cards={list.data!.cards} names={seven} size={58} bottom={bottomIndexes(seven, h.bottom)} />
                <div className="col small" style={{ flex: '1 1 180px', minWidth: 0, gap: 4 }}>
                  {h.note && <span style={{ fontSize: 14 }}>{h.note}</span>}
                  <span className="muted">{[resultLine(h), h.game > 1 ? 'after sideboarding' : 'game 1', h.player].filter(Boolean).join(' · ')}</span>
                  {gone.length > 0 && <span className="warn">Has {gone.join(', ')}, which {h.game > 1 ? 'this plan takes out' : 'the list no longer plays'}.</span>}
                  <button className="link small" style={{ alignSelf: 'flex-start', color: 'var(--muted)' }} onClick={() => unplug(h)}>Remove from guide</button>
                </div>
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}

// ---------- asking the team (Review page) ----------

export interface AskedHand {
  id: string; deck?: { id: string; name: string; format?: string }; opponent: string; side: Side; game: number; mulligans: number;
  cards: string[]; mine: boolean; answered: boolean; answers: number; createdAt: string; cardInfo: Cards;
}
interface Reveal { player?: string; kept: boolean; bottom: string[]; note: string; tags: string[]; answers: { player: string; kept: boolean; why?: string }[] }

const askTitle = (h: AskedHand) => `${h.deck?.name ?? 'Deck'} ${opponentLabel(h.opponent).replace(/^Unknown opponent$/, 'vs an unknown opponent')}`;
const askWhere = (h: AskedHand) => `${h.side === 'play' ? 'On the play' : 'On the draw'}, game ${h.game}. ${h.mulligans ? `After ${plural(h.mulligans, 'mulligan')}, keep ${7 - h.mulligans}.` : 'Seven cards.'}`;

/** Rows for the Review list: hands asked of the team. */
export function AskedHands() {
  const { data } = useApi<AskedHand[]>('/hands/asked');
  if (!data?.length) return null;
  const open = data.filter((h) => !h.mine && !h.answered);
  const rest = data.filter((h) => !open.includes(h));
  const row = (h: AskedHand) => (
    <tr key={h.id} className="click" onClick={() => go('review', 'hand', h.id)}>
      <td>{askTitle(h)}</td>
      <td className="muted">{h.answers ? `${h.answers} answered` : ''}</td>
      <td className="muted" style={{ width: 110 }}>{new Date(h.createdAt).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}</td>
    </tr>
  );
  return (
    <div className="col" style={{ maxWidth: 900 }}>
      <h2>Hands</h2>
      <div className="card" style={{ padding: '8px 20px' }}><table className="t"><tbody>{[...open, ...rest].map(row)}</tbody></table></div>
    </div>
  );
}

/** One asked hand: answer keep or mulligan blind, then see what the others said. */
export function AskedHandView({ id }: { id: string }) {
  const list = useApi<AskedHand[]>('/hands/asked');
  const toast = useToast();
  const h = list.data?.find((x) => x.id === id);
  const [why, setWhy] = useState('');
  const [reveal, setReveal] = useState<Reveal | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setReveal(null);
    if (h && (h.mine || h.answered)) api<Reveal>(`/hands/${h.id}/reveal`).then(setReveal).catch(() => {});
  }, [h?.id, h?.mine, h?.answered]);
  if (list.error) return <div className="bad">{list.error}</div>;
  if (!list.data) return null;
  if (!h) return <div className="card empty">This hand is no longer asked. <a href="#/review">Back to Review</a></div>;
  const answer = async (kept: boolean) => {
    setBusy(true);
    try { setReveal(await api<Reveal>(`/hands/${h.id}/answers`, { body: { kept, why } })); list.reload(); } catch (e: any) { toast(e.message); } finally { setBusy(false); }
  };
  // The asker's own call counts with the answers.
  const calls = reveal ? [reveal.kept, ...reveal.answers.map((a) => a.kept)] : [];
  const keeps = calls.filter(Boolean).length;
  return (
    <>
      <div className="bar"><a href="#/review">Review</a><span className="muted">/</span><h1>{askTitle(h)}</h1></div>
      <section className="card col" style={{ gap: 16 }}>
        <span className="muted">{askWhere(h)}</span>
        <Seven cards={h.cardInfo} names={h.cards} />
        {!reveal && !h.mine && (
          <div className="col" style={{ gap: 10, maxWidth: 620 }}>
            <input className="input" aria-label="Why" placeholder="Why (optional)" value={why} onChange={(e) => setWhy(e.target.value)} maxLength={2000} />
            <div className="bar" style={{ gap: 8 }}>
              <button className="btn primary" style={{ minWidth: 110 }} disabled={busy} onClick={() => answer(true)}>Keep</button>
              <button className="btn" style={{ minWidth: 110 }} disabled={busy} onClick={() => answer(false)}>Mulligan</button>
            </div>
            <span className="small muted">You see the others' answers after yours.</span>
          </div>
        )}
        {reveal && (
          <div className="col" style={{ gap: 0, borderTop: '1px solid var(--line)', maxWidth: 760 }}>
            <div style={{ padding: '12px 0 6px', fontWeight: 600 }}>{plural(keeps, 'keep', 'keep')}, {plural(calls.length - keeps, 'mulligan')}</div>
            <AnswerRow who={`${reveal.player ?? 'Asked'} (asked)`} kept={reveal.kept} why={[reveal.bottom.length ? `Bottom: ${reveal.bottom.join(', ')}.` : '', reveal.note].filter(Boolean).join(' ')} />
            {reveal.answers.map((a) => <AnswerRow key={a.player} who={a.player} kept={a.kept} why={a.why} />)}
          </div>
        )}
      </section>
    </>
  );
}

const AnswerRow = ({ who, kept, why }: { who: string; kept: boolean; why?: string }) => (
  <div className="bar" style={{ gap: 12, padding: '8px 0', borderBottom: '1px solid var(--line)', alignItems: 'baseline', flexWrap: 'nowrap' }}>
    <span style={{ width: 120, flex: '0 0 auto' }}>{who}</span>
    <strong className={kept ? '' : 'warn'} style={{ width: 90, flex: '0 0 auto' }}>{kept ? 'Keep' : 'Mulligan'}</strong>
    <span style={{ flex: 1 }}>{why}</span>
  </div>
);
