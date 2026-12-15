import { useMemo, useState } from 'react';
import type { CardInfo, Entry } from './types.ts';
import { ManaCost, useCardPreview } from './decklist.tsx';
import { COLOR_NAMES, COLORS, deckStats, type DeckStats } from './deckstats.ts';
import { Hint, Term } from './ui.tsx';

type Cards = Record<string, CardInfo>;
const KARSTEN_URL = 'https://www.tcgplayer.com/content/article/How-Many-Sources-Do-You-Need-to-Consistently-Cast-Your-Spells-A-2022-Update/dc23a7d2-0a16-4c0b-ad36-586fcca03ad8/';
const fmt = (n: number) => n.toFixed(2);
const Pip = ({ c, size }: { c: string; size?: number }) => <i className={`ms ms-cost ms-${c.toLowerCase()}`} style={size ? { fontSize: size } : undefined} aria-hidden />;

/** Five color toggles: show decks that play every picked color. */
export function ColorFilter({ value, onChange }: { value: string[]; onChange: (v: string[]) => void }) {
  return (
    <Hint tip="Show decks that play every picked color.">
      <div className="color-filter" role="group" aria-label="Colors">
        {COLORS.map((c) => {
          const on = value.includes(c);
          return (
            <button key={c} type="button" aria-label={COLOR_NAMES[c]} aria-pressed={on} className={on ? 'on' : ''}
              onClick={() => onChange(on ? value.filter((x) => x !== c) : [...value, c])}><Pip c={c} /></button>
          );
        })}
      </div>
    </Hint>
  );
}

const shortBy = (s: DeckStats['sources'][number]) => (s.needs[0] ? s.needs[0].need - s.have : 0);

/** One line above the decklist: average mana value and sources per color, a short color in warn. */
export function StatsSummary({ main, cards, onOpen }: { main: Entry[]; cards: Cards; onOpen: () => void }) {
  const st = useMemo(() => deckStats(main, cards), [main, cards]);
  if (!st.spells) return null;
  return (
    <button type="button" className="link stats-line" onClick={onOpen} aria-label="Open stats">
      <span>Avg {fmt(st.avg)}</span>
      {st.sources.map((s) => {
        const short = shortBy(s);
        return (
          <span key={s.color} className={short > 0 ? 'warn' : ''} title={`${COLOR_NAMES[s.color]}: ${s.have} sources${short > 0 ? `, ${s.needs[0].need} suggested for ${s.needs[0].name}` : ''}`}>
            <Pip c={s.color} /> {s.have}
          </span>
        );
      })}
    </button>
  );
}

export function StatsTab({ main, cards }: { main: Entry[]; cards: Cards }) {
  const st = useMemo(() => deckStats(main, cards), [main, cards]);
  const tallest = st.curve.reduce((a, b) => (b.creatures + b.other > a.creatures + a.other ? b : a), st.curve[0]);
  const [mv, setMv] = useState(tallest.mv);
  const [open, setOpen] = useState<string | null>(null);
  const { handlers, node } = useCardPreview(cards);
  const max = Math.max(...st.curve.map((b) => b.creatures + b.other), 1);
  const bar = st.curve[mv];
  const maxType = Math.max(...st.types.map((t) => t.n), 1);
  const label = (n: number) => (n === 7 ? '7+' : String(n));

  return (
    <div className="col stats" style={{ gap: 28 }}>
      <div className="stat-figures">
        <div><span className="small muted">Lands</span><strong>{st.lands}{st.backLands > 0 && <span className="muted"> + <Term tip="Cards with a land on the back.">{st.backLands}</Term></span>}</strong></div>
        <div><span className="small muted">Spells</span><strong>{st.spells}</strong></div>
        <div><span className="small muted"><Term tip={`Spells only. ${fmt(st.avgAll)} counting lands.`}>Average mana value</Term></span><strong>{fmt(st.avg)}</strong></div>
      </div>

      <div className="stats-row">
        <div className="col" style={{ flex: '1 1 380px', gap: 10 }}>
          <div className="bar" style={{ gap: 14, alignItems: 'baseline' }}>
            <h3 className="stats-h">Mana curve</h3>
            <span className="small muted stats-legend"><span><i className="sw cre" />Creatures</span><span><i className="sw oth" />Other spells</span></span>
          </div>
          <div className="curve-chart">
            {st.curve.map((b) => {
              const n = b.creatures + b.other;
              return (
                <button key={b.mv} type="button" className={b.mv === mv ? 'on' : ''} aria-pressed={b.mv === mv} onClick={() => setMv(b.mv)}
                  aria-label={`Mana value ${b.mv === 7 ? '7 or more' : b.mv}: ${n} cards`}>
                  <span className="n">{n || ''}</span>
                  <span className="stack">
                    <span className="oth" style={{ height: Math.round(150 * b.other / max) }} />
                    <span className="cre" style={{ height: Math.round(150 * b.creatures / max) }} />
                  </span>
                </button>
              );
            })}
          </div>
          <div className="curve-axis small muted">{st.curve.map((b) => <span key={b.mv}>{label(b.mv)}</span>)}</div>
        </div>
        <div className="col" style={{ flex: '1 1 260px', gap: 2 }}>
          <div style={{ fontWeight: 600, marginBottom: 6 }}>Mana value {label(mv)} <span className="muted" style={{ fontWeight: 400 }}>{bar.creatures + bar.other}</span></div>
          {bar.cards.map((c) => (
            <div key={c.name} className="dl-row small">
              <span className="dl-qty">{c.qty}</span>
              <span className="dl-name" {...handlers(c.name)}>{c.name}</span>
              <ManaCost cost={c.cost} />
            </div>
          ))}
        </div>
      </div>

      <div className="stats-row">
        <div className="col" style={{ flex: '1 1 220px', gap: 8 }}>
          <h3 className="stats-h">Types</h3>
          {st.types.map((t) => (
            <div key={t.name} className="type-row small">
              <span>{t.name}</span><span className="num">{t.n}</span><span className="track"><i style={{ width: `${Math.round(100 * t.n / maxType)}%` }} /></span>
            </div>
          ))}
        </div>
        {st.sources.length > 0 && (
          <div className="col" style={{ flex: '2 1 420px', gap: 0 }}>
            <div className="bar" style={{ alignItems: 'baseline', marginBottom: 8 }}>
              <h3 className="stats-h"><Term tip="Lands that make each color. A fetch land counts for each color it can find; a card with a land on the back counts.">Colored sources</Term></h3>
              <div className="grow" />
              <a className="small" href={KARSTEN_URL} target="_blank" rel="noreferrer">Karsten's numbers</a>
            </div>
            <div className="src-grid small muted src-head"><span>Color</span><span>Sources</span><span><Term tip="Sources Frank Karsten suggests to cast the card on curve about 9 times in 10 (2022 tables, 60-card decks).">Needed</Term></span><span>For</span></div>
            {st.sources.map((s) => {
              const top = s.needs[0];
              const short = shortBy(s);
              const isOpen = open === s.color;
              return (
                <div key={s.color} className="src-row">
                  <button type="button" className="src-grid" aria-expanded={isOpen} onClick={() => setOpen(isOpen ? null : s.color)}>
                    <span className="bar" style={{ gap: 8 }}><Pip c={s.color} size={15} />{COLOR_NAMES[s.color]}</span>
                    <span className="bar" style={{ gap: 10 }}>
                      <strong className={`num${short > 0 ? ' warn' : ''}`}>{s.have}</strong>
                      <span className="meter"><i className={short > 0 ? 'short' : ''} style={{ width: `${Math.min(100, Math.round(100 * s.have / 26))}%` }} />{top && <b style={{ left: `${Math.round(100 * top.need / 26)}%` }} />}</span>
                    </span>
                    <span className="num">{top ? top.need : '–'}{short > 0 && <span className="warn"> · {short} short</span>}</span>
                    <span className="bar" style={{ gap: 6, minWidth: 0, flexWrap: 'nowrap' }}>{top && <><span className="ellipsis">{top.name}</span><ManaCost cost={top.cost} /></>}</span>
                  </button>
                  {isOpen && (
                    <div className="src-detail small">
                      <div className="col" style={{ gap: 3 }}>
                        <span className="muted">Counted</span>
                        {s.lands.length ? s.lands.map((l) => <span key={l.name}>{l.qty} {l.name}{l.how && <span className="muted">{l.how === 'fetch' ? ' · fetch' : ' · land on back'}</span>}</span>) : <span className="muted">No lands make it.</span>}
                      </div>
                      {s.needs.length > 1 && (
                        <div className="col" style={{ gap: 3 }}>
                          <span className="muted">Next most demanding</span>
                          {s.needs.slice(1, 5).map((n) => <span key={n.name} className="bar" style={{ gap: 8 }}><span className="num" style={{ width: 22 }}>{n.need}</span>{n.name}</span>)}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>
      {node}
    </div>
  );
}
