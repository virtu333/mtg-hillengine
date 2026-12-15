import { useEffect, useState, type ReactNode } from 'react';
import type { CardInfo, Entry } from './types.ts';

type Cards = Record<string, CardInfo>;

const GROUPS = [
  ['Creatures', 'creature'], ['Planeswalkers', 'planeswalker'], ['Battles', 'battle'], ['Instants', 'instant'],
  ['Sorceries', 'sorcery'], ['Artifacts', 'artifact'], ['Enchantments', 'enchantment'], ['Lands', 'land'], ['Other', ''],
] as const;
type Group = (typeof GROUPS)[number][0];

/** Group by the front face's type, the way decklist sites do. Lands win over Creature (Dryad Arbor), Creature over Artifact/Enchantment. */
export function groupOf(c?: CardInfo): Group {
  const t = (c?.typeLine ?? '').split(' // ')[0];
  if (/\bLand\b/.test(t)) return 'Lands';
  if (/\bCreature\b/.test(t)) return 'Creatures';
  if (/\bPlaneswalker\b/.test(t)) return 'Planeswalkers';
  if (/\bBattle\b/.test(t)) return 'Battles';
  if (/\bInstant\b/.test(t)) return 'Instants';
  if (/\bSorcery\b/.test(t)) return 'Sorceries';
  if (/\bArtifact\b/.test(t)) return 'Artifacts';
  if (/\bEnchantment\b/.test(t)) return 'Enchantments';
  return 'Other';
}

export function groupEntries(es: Entry[], cards: Cards) {
  const sorted = [...es].sort((a, b) => (cards[a.name]?.cmc ?? 99) - (cards[b.name]?.cmc ?? 99) || a.name.localeCompare(b.name));
  return GROUPS.map(([name, icon]) => {
    const entries = sorted.filter((e) => groupOf(cards[e.name]) === name);
    return { name, icon, entries, n: entries.reduce((s, e) => s + e.qty, 0) };
  }).filter((g) => g.entries.length);
}

/** "{2}{W/U}{B/P}" -> mana-font classes. Only the front face of a split or double-faced card. */
export function manaSymbols(cost: string): string[] {
  return [...cost.split(' // ')[0].matchAll(/\{([^}]+)\}/g)].map((m) => m[1].replace(/\//g, '').toLowerCase());
}

export function ManaCost({ cost }: { cost?: string }) {
  const syms = manaSymbols(cost ?? '');
  if (!syms.length) return null;
  return (
    <span className="mana" role="img" aria-label={cost}>
      {syms.map((s, i) => <i key={i} className={`ms ms-cost ms-${s}`} />)}
    </span>
  );
}

/** Scryfall's image URLs differ only by size segment; the card data keeps the small one. */
export const imageUrl = (c: CardInfo | undefined, size: 'normal' | 'large' = 'normal') => c?.image?.replace('/small/', `/${size}/`);

/** Follows the pointer over a card name and shows the card. */
export function useCardPreview(cards: Cards) {
  const [p, setP] = useState<{ name: string; x: number; y: number } | null>(null);
  // Scrolling moves the row out from under a still pointer without a mouseleave.
  useEffect(() => {
    if (!p) return;
    const off = () => setP(null);
    window.addEventListener('scroll', off, true);
    return () => window.removeEventListener('scroll', off, true);
  }, [p]);
  useEffect(() => setP(null), [cards]);
  const handlers = (name: string) => ({
    onMouseEnter: (e: React.MouseEvent) => setP({ name, x: e.clientX, y: e.clientY }),
    onMouseMove: (e: React.MouseEvent) => setP({ name, x: e.clientX, y: e.clientY }),
    onMouseLeave: () => setP(null),
    onFocus: (e: React.FocusEvent) => { const r = e.currentTarget.getBoundingClientRect(); setP({ name, x: r.right, y: r.top + r.height / 2 }); },
    onBlur: () => setP(null),
    tabIndex: 0,
  });
  const src = p && imageUrl(cards[p.name]);
  const W = 250, H = 349;
  const node = src ? (
    <img className="card-preview" src={src} alt="" width={W} height={H}
      style={{
        left: p.x + 24 + W > window.innerWidth ? Math.max(8, p.x - 24 - W) : p.x + 24,
        top: Math.max(8, Math.min(p.y - H / 2, window.innerHeight - H - 8)),
      }} />
  ) : null;
  return { handlers, node };
}

/** Cards that may not work right in games, by name, with the rules text the game doesn't handle. */
type Gaps = Record<string, string>;

function TextList({ main, side, cards, gaps }: { main: Entry[]; side: Entry[]; cards: Cards; gaps?: Gaps }) {
  const { handlers, node } = useCardPreview(cards);
  const block = (title: ReactNode, entries: Entry[], key: string, cls = '') => (
    <div key={key} className={`dl-group ${cls}`}>
      <h4>{title}</h4>
      {entries.map((e) => (
        <div key={e.name} className="dl-row">
          <span className="dl-qty">{e.qty}</span>
          <span className={`dl-name${cards[e.name] ? '' : ' bad'}${gaps?.[e.name] ? ' gap-card' : ''}`} title={gaps?.[e.name] ?? cards[e.name]?.typeLine} {...handlers(e.name)}>{e.name}</span>
          <ManaCost cost={cards[e.name]?.manaCost} />
        </div>
      ))}
    </div>
  );
  const sideN = side.reduce((s, e) => s + e.qty, 0);
  return (
    <div className="dl-text">
      {groupEntries(main, cards).map((g) => block(<><TypeIcon icon={g.icon} />{g.name} <span className="muted">{g.n}</span></>, g.entries, g.name))}
      {side.length > 0 && block(<>Sideboard <span className="muted">{sideN}</span></>, [...side].sort((a, b) => (cards[a.name]?.cmc ?? 99) - (cards[b.name]?.cmc ?? 99) || a.name.localeCompare(b.name)), 'side', 'dl-side')}
      {node}
    </div>
  );
}

const TypeIcon = ({ icon }: { icon: string }) => (icon ? <i className={`ms ms-${icon} dl-icon`} aria-hidden /> : null);

function VisualList({ title, entries, cards }: { title: ReactNode; entries: Entry[]; cards: Cards }) {
  const { handlers, node } = useCardPreview(cards);
  const groups = groupEntries(entries, cards);
  return (
    <div className="col" style={{ gap: 12 }}>
      {title}
      <div className="dl-visual">
        {groups.map((g) => (
          <div key={g.name} className="dl-stack" role="group" aria-label={`${g.name} ${g.n}`}>
            {g.entries.map((e) => {
              const src = imageUrl(cards[e.name]);
              return (
                <div key={e.name} className="dl-card" {...handlers(e.name)}>
                  {src ? <img src={src} alt={e.name} loading="lazy" /> : <div className="dl-noimg">{e.name}</div>}
                  {e.qty > 1 && <span className="dl-badge">{e.qty}</span>}
                </div>
              );
            })}
          </div>
        ))}
      </div>
      {node}
    </div>
  );
}

const VIEW_KEY = 'decklist-view';

export function Decklist({ main, side, cards, mainCount, sideCount, extra, gaps }: { main: Entry[]; side: Entry[]; cards: Cards; mainCount: number; sideCount: number; extra?: ReactNode; gaps?: Gaps }) {
  const [view, setView] = useState<'list' | 'visual'>(() => { try { return localStorage.getItem(VIEW_KEY) === 'visual' ? 'visual' : 'list'; } catch { return 'list'; } });
  const pick = (v: 'list' | 'visual') => { setView(v); try { localStorage.setItem(VIEW_KEY, v); } catch { /* storage blocked */ } };
  return (
    <div className="col" style={{ gap: 16 }}>
      <div className="bar" style={{ gap: 4 }}>
        <span className="muted">{mainCount} cards</span>
        {extra}
        <div className="grow" />
        {(['list', 'visual'] as const).map((v) => (
          <button key={v} className={`btn small ${view === v ? 'seg-on' : 'ghost'}`} aria-pressed={view === v} onClick={() => pick(v)}>{v === 'list' ? 'List' : 'Visual'}</button>
        ))}
      </div>
      {view === 'list' ? (
        <TextList main={main} side={side} cards={cards} gaps={gaps} />
      ) : (
        <>
          <VisualList title={null} entries={main} cards={cards} />
          {side.length > 0 && <VisualList title={<h4 className="dl-h">Sideboard <span className="muted">{sideCount}</span></h4>} entries={side} cards={cards} />}
        </>
      )}
    </div>
  );
}

/** Nonland cards by mana value, 1 to 6+ (0 counts as 1). */
export function ManaCurve({ main, cards }: { main: Entry[]; cards: Cards }) {
  const n = [0, 0, 0, 0, 0, 0];
  for (const e of main) {
    const c = cards[e.name];
    if (!c || groupOf(c) === 'Lands') continue;
    n[Math.min(Math.max(Math.round(c.cmc), 1), 6) - 1] += e.qty;
  }
  const max = Math.max(...n, 1);
  return (
    <span className="curve" role="img" aria-label={`Mana curve: ${n.map((x, i) => `${x} at ${i === 5 ? '6 or more' : i + 1}`).join(', ')}`}>
      {n.map((x, i) => <div key={i} title={`${x}`}><i style={{ height: Math.max(2, Math.round(16 * x / max)) }} /><span>{i === 5 ? '6+' : i + 1}</span></div>)}
    </span>
  );
}
