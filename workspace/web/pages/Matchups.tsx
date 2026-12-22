import { useContext, useMemo, useState, type ReactNode } from 'react';
import type { Matrix } from '../../shared/analytics.ts';
import { COUNTED_MODES, isFocus, lossReasonLabel, MODE_INFO, type Deck, type Match, type SessionMode, type VoiceNote } from '../../shared/model.ts';
import type { OutsideMatrix } from '../../shared/outside.ts';
import type { SimMatrix } from '../../shared/sim.ts';
import type { GuideBranch } from '../../shared/guide.ts';
import { MeCtx } from '../auth.tsx';
import { ColorPips } from '../colors.tsx';
import { useFormat } from '../format.tsx';
import { Art } from '../picture.tsx';
import { usePlay } from '../play.tsx';
import { drawable, field, outsideRates, p100, rateTitle, simRates, Skyline, slots, sure, teamRates, useWidth, type Rate, type RateRow, type Rates, type Source } from '../rates.tsx';
import { fmtDate, Hint, Modal, pct, rec, Segments, Term, useApi, usePhone } from '../ui.tsx';
import type { DeckSummary, GuideView } from '../types.ts';
import { Playback } from '../voice.tsx';
import { COVERAGE_TIP, FIELD_WIN_TIP } from '../terms.ts';
import { Pick } from './OutsideMatchups.tsx';
import { SimNotes } from './SimMatchups.tsx';

const MODES: [string, string][] = [[COUNTED_MODES, 'All counted'], ['counted', 'Team games'], ['controlled', 'Question tests'], ['ladder', 'MTGO / Arena'], ['tournament', 'Tournaments'], ['rehearsal', 'Mock tournaments']];
const SOURCES = [['team', 'Our matches'], ['outside', 'Outside results'], ['sim', 'Simulated']] as const;
const SHORT = [['team', 'Ours'], ['outside', 'Outside'], ['sim', 'Simulated']] as const;
/** How many opponents the chart shows, and how many rows the list starts with. */
const SHOWN = 10;

const useSource = () => {
  const [source, set] = useState<Source | null>(() => { try { return localStorage.getItem('cw.matchups') as Source | null; } catch { return null; } });
  return [source, (s: Source) => { set(s); try { localStorage.setItem('cw.matchups', s); } catch { /* storage blocked */ } }] as const;
};

/** Each focus deck against the field, from one source at a time, then one deck's matchups from all three. */
export function MatchupsPage({ deck, opp }: { deck?: string; opp?: string }) {
  const { format } = useFormat();
  return <Matchups key={format} format={format} deck={deck} opp={opp} />;
}

function Matchups({ format, deck: startDeck, opp: startOpp }: { format: string; deck?: string; opp?: string }) {
  const phone = usePhone();
  const [picked, setSource] = useSource();
  const [modes, setModes] = useState(COUNTED_MODES);
  const [currentOnly, setCurrentOnly] = useState(false);
  // Which table help the games were played with. '' means any, including games logged by hand.
  const [assist, setAssist] = useState('');
  const [study, setStudy] = useState('');
  const [bot, setBot] = useState('');
  const matrix = useApi<Matrix>(`/analytics/matrix?modes=${modes}&current=${currentOnly ? 1 : 0}&format=${format}${assist ? `&assist=${assist}` : ''}`).data;
  const outside = useApi<OutsideMatrix>(`/analytics/outside?format=${format}${study ? `&id=${encodeURIComponent(study)}` : ''}`).data;
  const sim = useApi<SimMatrix>(`/analytics/sim-matrix?format=${format}${bot ? `&pilot=${encodeURIComponent(bot)}` : ''}`).data;
  const decks = useApi<DeckSummary[]>('/decks').data;
  const all = useMemo(() => ({ team: matrix && teamRates(matrix), outside: outside && outsideRates(outside), sim: sim && simRates(sim) }), [matrix, outside, sim]);
  const [sel, setSel] = useState<{ deck?: string; opp?: string }>({ deck: startDeck, opp: startOpp });
  const [open, setOpen] = useState(!!startOpp);

  // Every deck any source knows, once, so switching source keeps every column where it is.
  const columns = useMemo(() => [...new Map(Object.values(all).flatMap((r) => r?.columns ?? []).map((d) => [d.id, d])).values()], [all]);
  const rowDecks = useMemo(() => {
    const ds = [...new Map(Object.values(all).flatMap((r) => r?.rows ?? []).map((r) => [r.deck.id, r.deck])).values()];
    const focus = ds.filter(isFocus);
    return (focus.length ? focus : ds).sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0) || a.name.localeCompare(b.name));
  }, [all]);
  if (!matrix || !outside || !sim) return <h1>Matchups</h1>;

  // Until someone picks a source, start with the one that has the most to show.
  const has = (s: Source) => all[s]!.rows.some((r) => Object.values(r.rates).some(drawable));
  const source: Source = picked && SOURCES.some(([s]) => s === picked) ? picked : has('outside') ? 'outside' : has('team') || !has('sim') ? 'team' : 'sim';
  const rates = all[source]!;
  const rowOf = (r: Rates | undefined, d: Deck): RateRow => r?.rows.find((x) => x.deck.id === d.id) ?? { deck: d, rates: {} };
  const { shown, rest } = field(columns, SHOWN);
  const deck = rowDecks.find((d) => d.id === sel.deck) ?? rowDecks[0];
  const info = (id: string) => decks?.find((d) => d.id === id);
  const summary = (d: Deck) => info(d.id);

  const s = outside.study;
  const about: ReactNode = source === 'team' ? 'Matches the team played that count toward win rates.'
    : source === 'sim' ? 'Computer against computer, from our simulator.'
    : s ? <>{s.url ? <a href={s.url} target="_blank" rel="noreferrer">{s.source}</a> : s.source}, {s.window}. {s.label}.</> : 'Published win rates from outside the team.';
  const filters = source === 'team' ? (
    <>
      <select className="select small" aria-label="Matches from" value={modes} onChange={(e) => setModes(e.target.value)}>{MODES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select>
      <Hint tip="Which table the games were played on. Any includes games logged by hand."><select className="select small" aria-label="Table help" value={assist} onChange={(e) => setAssist(e.target.value)}>
        <option value="">Any table help</option>
        <option value="rehearsal">Table help off</option>
        <option value="practice">Table help on</option>
      </select></Hint>
      <label className="small bar" style={{ gap: 6 }}><input type="checkbox" checked={currentOnly} onChange={(e) => setCurrentOnly(e.target.checked)} /><Term tip="Leave out matches played with older versions and variants of each deck.">Newest lists only</Term></label>
    </>
  ) : source === 'outside' ? outside.studies.length > 1 && (
    <select className="select small" aria-label="Outside results" value={s?.id} onChange={(e) => setStudy(e.target.value)}>{outside.studies.map((x) => <option key={x.id} value={x.id}>{x.source}, {fmtDate(x.fetchedAt)}</option>)}</select>
  ) : sim.pilots.length > 1 && (
    <Hint tip="Which bot played the decks."><select className="select small" aria-label="Bot" value={sim.pilot} onChange={(e) => setBot(e.target.value)}>{sim.pilots.map((p) => <option key={p} value={p}>{p}</option>)}</select></Hint>
  );
  const switcher = <Segments label="Results from" value={source} onChange={setSource} options={phone ? SHORT : SOURCES} />;
  const empty = !has(source) && <div className="empty">{source === 'team' ? 'No counted matches yet. Bars appear after three matches.' : source === 'outside' ? (s ? `None of the decks in ${s.source}'s results match a deck here.` : 'No outside results yet.') : 'No simulated results yet.'}</div>;
  if (!deck) return <><div className="bar"><h1>Matchups</h1><div className="grow" />{switcher}</div>{filters && <div className="bar">{filters}</div>}{empty || <div className="empty">No focus decks yet.</div>}</>;

  const row = rowOf(rates, deck);
  // Opponents with nothing from any source would only be empty lines.
  const known = (d: Deck) => d.id !== deck.id && (['team', 'outside', 'sim'] as const).some((x) => rowOf(all[x], deck).rates[d.id]?.n);
  const list = [...shown.filter((d) => d.id !== deck.id), ...rest.filter(known)];
  const oppDeck = list.find((d) => d.id === sel.opp) ?? (phone ? undefined : list.find(known) ?? list[0]);
  const pick = (d: string, o?: string) => { setSel({ deck: d, opp: o ?? sel.opp }); if (o) setOpen(true); };
  const detail = oppDeck && (
    <Detail key={`${deck.id}-${oppDeck.id}`} deck={deck} opp={oppDeck} bare={phone}
      ours={rowOf(all.team, deck).rates[oppDeck.id]} out={rowOf(all.outside, deck).rates[oppDeck.id]} simulated={rowOf(all.sim, deck).rates[oppDeck.id]}
      cell={matrix.rows.find((r) => r.deck.id === deck.id)?.cells[oppDeck.id]} simCell={sim.rows.find((r) => r.deck.id === deck.id)?.cells[oppDeck.id]} archetypes={s?.archetypes} />
  );
  const overall = source === 'outside' ? outside.rows.find((r) => r.deck.id === deck.id)?.overall : undefined;
  const everyone = overall && <span className="small muted">Against everyone in these results: {pct(overall.winRate.p)} over {overall.n.toLocaleString()} matches.</span>;

  if (phone) {
    return (
      <>
        <h1>Matchups</h1>
        <div className="mu-chips">{rowDecks.map((d) => <button key={d.id} aria-label={d.name} aria-pressed={d.id === deck.id} onClick={() => setSel({ deck: d.id })}><Art image={summary(d)?.picture?.image}>{!summary(d)?.picture && <span>{d.name}</span>}</Art></button>)}</div>
        <div className="bar" style={{ flexWrap: 'nowrap', alignItems: 'baseline' }}><h2 className="grow">{deck.name}</h2><FieldRate row={row} source={source} /></div>
        {switcher}
        <div className="small muted">{about}</div>
        {filters && <div className="bar" style={{ gap: 8 }}>{filters}</div>}
        {empty || <div>{list.map((d) => <PhoneRow key={d.id} d={d} r={row.rates[d.id]} ours={rowOf(all.team, deck).rates[d.id]} source={source} onOpen={() => pick(deck.id, d.id)} />)}</div>}
        {everyone}
        {source === 'outside' && s?.pick && <Pick pick={s.pick} />}
        {source === 'outside' && s?.note && <div className="small muted" style={{ whiteSpace: 'pre-wrap' }}>{s.note}</div>}
        {open && oppDeck && <Modal title={`${deck.name} vs ${oppDeck.name}`} sheet onClose={() => setOpen(false)}>{detail}</Modal>}
      </>
    );
  }
  return (
    <>
      <div className="mu-top">
        <div><h1>Matchups</h1><div className="muted" style={{ marginTop: 8 }}>{about}</div></div>
        <div className="col" style={{ alignItems: 'flex-end' }}>{switcher}<div className="bar" style={{ gap: 12 }}>{filters}</div></div>
      </div>
      {empty || (
        <section>
          <div className="mu-grid mu-heads"><span className="small muted">Width is share of the field</span><Heads decks={shown} /><Term tip={FIELD_WIN_TIP}>Whole field</Term></div>
          {rowDecks.map((d) => (
            <div key={d.id} className={`mu-grid mu-row${d.id === deck.id ? ' on' : ''}`}>
              <button className="mu-deck" aria-pressed={d.id === deck.id} onClick={() => pick(d.id)}>
                <Art image={summary(d)?.picture?.image} />
                <span><span className="mu-name">{d.name}</span><ColorPips colors={summary(d)?.colors} size={13} /></span>
              </button>
              <Skyline row={rowOf(rates, d)} decks={shown} source={source} height={132} selected={d.id === deck.id ? oppDeck?.id : undefined} onSelect={(o) => pick(d.id, o)} />
              <FieldRate row={rowOf(rates, d)} source={source} />
            </div>
          ))}
          <div className="mu-key small muted"><i className="up" />Ahead <i className="down" />Behind <i className="up pale" /><i className="down pale" />Pale: could still be even {source === 'sim' && rates.rows.some((r) => Object.values(r.rates).some((x) => x.warn)) && <span>! Open the matchup to see what to watch for</span>}</div>
        </section>
      )}
      <div className="mu-below">
        <Ranges deck={deck} list={list} rows={{ team: rowOf(all.team, deck), outside: rowOf(all.outside, deck), sim: rowOf(all.sim, deck) }} selected={oppDeck?.id} onSelect={(o) => pick(deck.id, o)} foot={everyone} />
        {detail}
      </div>
      {source === 'outside' && s?.pick && <Pick pick={s.pick} />}
      {source === 'outside' && s?.note && <div className="small muted" style={{ maxWidth: 900, whiteSpace: 'pre-wrap' }}>{s.note}</div>}
    </>
  );
}

/** A deck's win rate against the whole field, and how much of the field that covers when it isn't all. */
function FieldRate({ row, source }: { row: RateRow; source: Source }) {
  const f = row.field;
  return (
    <div className="mu-field">
      <span className="fig">{f ? (source === 'outside' ? `${(f.winRate * 100).toFixed(1)}%` : pct(f.winRate)) : '—'}</span>
      {f && f.coverage < 0.95 && <span className="small muted"><Term tip={COVERAGE_TIP}>{pct(f.coverage)} of field</Term></span>}
    </div>
  );
}

function Heads({ decks }: { decks: Deck[] }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  return (
    <div ref={ref} className="mu-cols">
      {slots(decks, width, 3).map(({ deck, x, w }) => <div key={deck.id} style={{ left: x - 1, width: w + 2 }} title={deck.name}><span lang="en">{deck.name}</span>{!!deck.fieldShare && <span className="muted">{p100(deck.fieldShare)}%</span>}</div>)}
    </div>
  );
}

function PhoneRow({ d, r, ours, source, onOpen }: { d: Deck; r?: Rate; ours?: Rate; source: Source; onOpen: () => void }) {
  const ok = drawable(r);
  const reach = ok ? Math.min(1, Math.abs(r.p - 0.5) / 0.27) * 50 : 0;
  const sub = [d.fieldShare ? `${p100(d.fieldShare)}%` : '', ours?.n ? `ours ${rec({ w: ours.w!, l: ours.l!, d: ours.d! })}` : source === 'team' ? '' : 'ours none'].filter(Boolean).join(', ');
  return (
    <button className="mu-line" onClick={onOpen}>
      <span className="grow">{d.name}<span className="small muted">{sub}</span></span>
      <span className="mu-bar" aria-hidden="true">{ok && <i className={`${r.p >= 0.5 ? 'up' : 'down'}${sure(r) ? '' : ' pale'}`} style={r.p >= 0.5 ? { left: '50%', width: `${reach}%` } : { right: '50%', width: `${reach}%` }} />}</span>
      <span className="mu-num" style={{ fontWeight: ok && sure(r) ? 600 : 400 }}>{ok ? `${p100(r.p)}%${r.warn ? '!' : ''}` : <span className="muted">—</span>}</span>
    </button>
  );
}

/** One deck's matchups: our results, the likely range from outside, and the simulator, on one scale. */
function Ranges({ deck, list, rows, selected, onSelect, foot }: { deck: Deck; list: Deck[]; rows: Record<Source, RateRow>; selected?: string; onSelect: (id: string) => void; foot?: ReactNode }) {
  const [more, setMore] = useState(false);
  const cut = more || list.length <= SHOWN + 2 ? list : list.slice(0, SHOWN);
  return (
    <section>
      <div className="mu-title"><h2>{deck.name}, matchup by matchup</h2><div className="mu-key small muted"><i className="ours" />Ours <i className="range" />Outside, likely range <i className="simd" />Simulated</div></div>
      <div className="mu-range mu-scale small muted" aria-hidden="true"><span /><span className="track">{[0, 25, 50, 75, 100].map((n) => <em key={n} style={{ left: `${n}%` }}>{n}%</em>)}</span><span>Ours</span></div>
      {cut.map((d) => {
        const t = rows.team.rates[d.id], o = rows.outside.rates[d.id], m = rows.sim.rates[d.id];
        const titles = [t?.n && rateTitle('Ours, ' + deck.name, d.name, t, 'team'), o?.n && rateTitle('Outside, ' + deck.name, d.name, o, 'outside'), m?.n && rateTitle('Simulated, ' + deck.name, d.name, m, 'sim')].filter(Boolean).join('\n');
        return (
          <button key={d.id} className={`mu-range${d.id === selected ? ' on' : ''}`} aria-pressed={d.id === selected} onClick={() => onSelect(d.id)} title={titles || `No results against ${d.name} yet`}>
            <span className="ellipsis">{d.name}</span>
            <span className="track">
              {[0, 25, 50, 75, 100].map((n) => <u key={n} className={n === 50 ? 'even' : ''} style={{ left: `${n}%` }} />)}
              {!!o?.n && <><i className="range" style={{ left: `${o.lo * 100}%`, width: `${(o.hi - o.lo) * 100}%` }} /><i className="mid" style={{ left: `${o.p * 100}%` }} /></>}
              {!!m?.n && <i className="simd" style={{ left: `${m.p * 100}%` }} />}
              {!!t?.n && <i className="ours" style={{ left: `${t.p * 100}%`, ['--s' as string]: `${Math.min(18, 7 + Math.sqrt(t.n) * 2.4)}px` }} />}
            </span>
            <span className="num">{t?.n ? rec({ w: t.w!, l: t.l!, d: t.d! }) : <span className="muted">none</span>}</span>
          </button>
        );
      })}
      {cut.length < list.length && <button className="link small" style={{ marginTop: 12 }} onClick={() => setMore(true)}>Show {list.length - cut.length} more</button>}
      {foot && <div style={{ marginTop: 12 }}>{foot}</div>}
    </section>
  );
}

/** What the numbers say together, in a sentence or two. */
function verdict(ours: Rate | undefined, out: Rate | undefined, sim: Rate | undefined): string {
  const parts: string[] = [];
  parts.push(!ours?.n ? "We haven't played this one yet." : `We are ${rec({ w: ours.w!, l: ours.l!, d: ours.d! })}.`);
  if (out?.n) {
    const clash = drawable(ours) && sure(out) && (ours.p - 0.5) * (out.p - 0.5) < 0;
    parts.push(`Outside results say ${p100(out.p)}% over ${out.n} matches${clash ? ', so this one needs more games' : ''}.`);
  }
  if (sim?.n) parts.push(`The simulator says ${p100(sim.p)}%.`);
  return parts.join(' ');
}

function Detail({ deck, opp, ours, out, simulated, cell, simCell, archetypes, bare }: { deck: Deck; opp: Deck; ours?: Rate; out?: Rate; simulated?: Rate; cell?: Matrix['rows'][number]['cells'][string]; simCell?: SimMatrix['rows'][number]['cells'][string]; archetypes?: Record<string, string>; bare?: boolean }) {
  const play = usePlay();
  const { meta } = useContext(MeCtx);
  const losses = Object.entries(cell?.lossReasons ?? {}).sort((a, b) => b[1] - a[1]);
  const max = Math.max(1, ...losses.map(([, n]) => n));
  const read = archetypes && (archetypes[deck.name] ?? deck.name) !== deck.name || archetypes && (archetypes[opp.name] ?? opp.name) !== opp.name;
  return (
    <section className="mu-detail">
      {!bare && <h2>Against {opp.name}</h2>}
      <div>{verdict(ours, out, simulated)}</div>
      {out?.n && read ? <div className="small muted">Outside results are read as {archetypes![deck.name] ?? deck.name} against {archetypes![opp.name] ?? opp.name}.</div> : null}
      {cell && (
        <table className="t">
          <thead><tr><th>Our games</th><th className="num">Won–lost</th></tr></thead>
          <tbody>{([['Game 1', cell.game1], ['After sideboarding', cell.postBoard], ['On the play', cell.onPlay], ['On the draw', cell.onDraw]] as const).map(([l, r]) => <tr key={l}><td className="muted">{l}</td><td className="num">{rec(r)}</td></tr>)}</tbody>
        </table>
      )}
      {!!losses.length && (
        <div className="col bars" style={{ gap: 6 }}>
          <div className="small muted">Why we lost</div>
          {losses.map(([why, n]) => <div key={why}><span>{lossReasonLabel(why)}</span><i style={{ width: (n / max) * 130, background: why === 'Untagged' ? 'var(--mark)' : 'var(--bad)' }} /><span className="num">{n}</span></div>)}
        </div>
      )}
      <GuideLines deck={deck} opp={opp} />
      <div className="bar">
        {meta?.game && <button className="btn primary" onClick={() => play({ deckId: deck.id, botDeckId: opp.id })}>Play {deck.name}</button>}
        <a className="btn as-link" href={`#/decks/${encodeURIComponent(deck.id)}/guide/${encodeURIComponent(opp.name)}`}>Open the guide</a>
      </div>
      {simCell && <details open={simulated?.warn}><summary className="small">{simulated?.warn ? 'Read the simulated number with care' : 'How the simulated number was made'}</summary><SimNotes c={simCell} /></details>}
      <MatchupNotes deck={deck.id} opp={opp.id} />
    </section>
  );
}

const cards = (es: GuideBranch['ins']) => es.map((e) => `${e.qty} ${e.name}`).join(', ');
const SIDE = { play: 'On the play', draw: 'On the draw', either: '' };

/** The newest guide's swaps for this matchup. */
function GuideLines({ deck, opp }: { deck: Deck; opp: Deck }) {
  const guides = useApi<GuideView[]>('/guides').data;
  const mine = guides?.filter((g) => g.deck?.id === deck.id).sort((a, b) => (b.version?.number ?? 0) - (a.version?.number ?? 0));
  const lines = mine?.map((g) => g.branches.filter((b) => b.opponent.trim().toLowerCase() === opp.name.toLowerCase() && (b.ins.length || b.outs.length || b.note?.trim()))).find((bs) => bs.length);
  if (!lines) return null;
  return (
    <div className="col" style={{ gap: 10 }}>
      {lines.map((b) => (
        <div key={b.id}>
          {(b.side !== 'either' || b.condition) && <div className="small muted">{[SIDE[b.side], b.condition].filter(Boolean).join(', ')}</div>}
          {(b.ins.length > 0 || b.outs.length > 0) && <div>{b.ins.length > 0 && <><span className="muted">In</span> {cards(b.ins)}. </>}{b.outs.length > 0 && <><span className="muted">Out</span> {cards(b.outs)}.</>}</div>}
          {b.note?.trim() && <div className="small muted">{b.note}</div>}
        </div>
      ))}
    </div>
  );
}

type NoteRow = Match & { date: string; score: string; result: string; mode: SessionMode; aDeckName: string; voice: VoiceNote[] };

/** Everything the team wrote or recorded about this matchup, newest first. Includes uncounted matches. */
function MatchupNotes({ deck, opp }: { deck: string; opp: string }) {
  const { data } = useApi<NoteRow[]>(`/notes/matchup?deck=${encodeURIComponent(deck)}&opp=${encodeURIComponent(opp)}`, [deck, opp]);
  if (!data?.length) return null;
  return (
    <div className="col" style={{ gap: 16 }}>
      <div className="small muted">Notes</div>
      {data.map((m) => (
        <div key={m.id} className="col" style={{ gap: 4 }}>
          <div className="small muted">
            {fmtDate(m.date)} · <span className={m.result === 'W' ? 'good' : m.result === 'L' ? 'warn' : ''}>{m.score}</span> · {m.aPlayer ?? 'Us'} vs {m.bPlayer ?? 'Them'} · {m.aDeckName}
            {!MODE_INFO[m.mode].isData && ' · not counted'}
            {!!m.lossReasons?.length && <> · {m.lossReasons.map(lossReasonLabel).join(', ')}</>}
          </div>
          {m.notes && <div style={{ whiteSpace: 'pre-wrap' }}>{m.notes}</div>}
          {m.games.filter((g) => g.note).map((g) => <div key={g.number} className="small" style={{ whiteSpace: 'pre-wrap' }}>G{g.number} {g.aOnPlay ? 'play' : 'draw'}, {g.winner === 'a' ? 'won' : g.winner === 'b' ? 'lost' : 'drew'}: {g.note}</div>)}
          {!!m.voice.length && <div className="bar" style={{ gap: 12 }}>{m.voice.map((n) => <span key={n.id} className="small muted bar" style={{ gap: 4 }}>{n.game ? `G${n.game}` : 'Match'} <Playback note={n} /></span>)}</div>}
        </div>
      ))}
    </div>
  );
}
