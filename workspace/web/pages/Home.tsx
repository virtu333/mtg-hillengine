import { useContext, useMemo } from 'react';
import { MeCtx, useMe } from '../auth.tsx';
import { ColorPips } from '../colors.tsx';
import { useFormat, formatName } from '../format.tsx';
import { Avatar, Avatars } from '../people.tsx';
import { Art, artUrl } from '../picture.tsx';
import { usePlay } from '../play.tsx';
import { drawable, field, Skyline, useOutsideRates, useWidth, teamRates } from '../rates.tsx';
import { fmtDate, go, useApi } from '../ui.tsx';
import type { DeckSummary, Question } from '../types.ts';
import { isFocus, MODE_INFO } from '../../shared/model.ts';
import type { Matrix } from '../../shared/analytics.ts';
import { addDays, daysBetween, type TourEvent } from '../../shared/events.ts';
import type { HomeMatch, HomeView } from '../../shared/home.ts';

interface Spot { id: string; answered: boolean; forMe: boolean; resolved?: string; at?: { game: number; turn: number; yourTurn: boolean; life: [number, number]; handSize: number; hand: { name: string; image: string }[] } }

/** "SCG CON St. Louis" is "St. Louis" to the team. */
export const shortEvent = (name: string) => name.replace(/^SCG CON\s+/i, '');
const longDate = (iso: string) => new Date(iso + 'T12:00:00').toLocaleDateString(undefined, { month: 'long', day: 'numeric' });
const weekday = (iso: string, today: string) => {
  const ago = daysBetween(iso, today);
  return ago === 0 ? 'today' : ago === 1 ? 'yesterday' : ago < 7 ? new Date(iso + 'T12:00:00').toLocaleDateString(undefined, { weekday: 'long' }) : fmtDate(iso);
};
const COUNTED = Object.entries(MODE_INFO).filter(([, i]) => i.isData).map(([k]) => k).join(',');

export function HomePage() {
  const { format } = useFormat();
  const { meta } = useContext(MeCtx);
  const home = useApi<HomeView>(`/home?format=${format}`).data;
  const allDecks = useApi<DeckSummary[]>('/decks').data;
  const outside = useOutsideRates(format);
  const matrix = useApi<Matrix>(`/analytics/matrix?modes=${COUNTED}&current=0&format=${format}`).data;
  const team = useMemo(() => matrix && teamRates(matrix), [matrix]);
  const questions = useApi<Question[]>('/questions').data;
  const reviews = useApi<Spot[]>('/reviews').data;
  const play = usePlay();

  const decks = allDecks?.filter((d) => d.format === format && !d.archived);
  const focus = decks?.filter(isFocus).sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0));
  const next = questions?.filter((q) => q.status === 'open' || q.status === 'testing').slice(0, 4);
  // The ones still waiting for this person come first.
  const spots = reviews?.filter((r) => !r.answered && !r.resolved && r.at).sort((a, b) => Number(b.forMe) - Number(a.forMe)).slice(0, 3);
  return (
    <div className="home">
      {home && <Ahead home={home} format={format} />}
      {!!focus?.length && (
        <section>
          <div className="home-head"><h2>Focus decks</h2><a className="quiet small" href="#/decks">All {decks!.length} decks</a></div>
          <div className="tiles">
            {focus.map((d) => {
              const out = outside?.rows.find((r) => r.deck.id === d.id), ours = team?.rows.find((r) => r.deck.id === d.id);
              const rec = Object.values(ours?.rates ?? {}).reduce((n, r) => ({ w: n.w + (r.w ?? 0), l: n.l + (r.l ?? 0) }), { w: 0, l: 0 });
              // Outside results cover more of the field; before there are any, the team's own.
              const [rates, row] = out?.field ? [outside!, out] : [team, ours];
              const cols = rates ? field(rates.columns).shown : [];
              return (
                <a key={d.id} className="tile" href={`#/decks/${d.id}`}>
                  <Art image={d.picture?.image}><div className="tile-name"><h3>{d.name}</h3><ColorPips colors={d.colors} size={14} /></div></Art>
                  <div className="tile-body">
                    <div><b className="fig">{out?.field ? `${(out.field.winRate * 100).toFixed(1)}%` : '—'}</b><span className="small muted">against the field</span></div>
                    <div className="right"><b className="fig">{rec.w}–{rec.l}</b><span className="small muted">our matches</span></div>
                    <div className="tile-line">{row && cols.length > 0 && Object.values(row.rates).some(drawable) && <Skyline row={row} decks={cols} source={out?.field ? 'outside' : 'team'} height={44} small />}</div>
                  </div>
                </a>
              );
            })}
          </div>
        </section>
      )}
      <div className="home-cols">
        {!!next?.length && (
          <section>
            <div className="home-head"><h2>Test next</h2><a className="quiet small" href="#/questions">All questions</a></div>
            {next.map((q) => (
              <div key={q.id} className="home-row">
                {q.owner ? <Avatar name={q.owner} /> : <span className="av none" aria-hidden="true">?</span>}
                <a className="grow plain" href="#/questions">{q.title}</a>
                {meta?.game && <button className="btn" onClick={() => play({ questionId: q.id })}>Play</button>}
              </div>
            ))}
          </section>
        )}
        {!!home?.latest.length && (
          <section>
            <div className="home-head"><h2>Latest matches</h2><a className="quiet small" href="#/sessions">All matches</a></div>
            {home.latest.map((m) => <LatestRow key={m.id} m={m} today={home.today} />)}
          </section>
        )}
        {!!spots?.length && (
          <section>
            <div className="home-head"><h2>Spots to review</h2><a className="quiet small" href="#/review">All spots</a></div>
            {spots.map((r) => (
              <a key={r.id} className="home-row plain" href={`#/review/${r.id}`}>
                <span className="spot-art">{r.at!.hand.map((c) => <img key={c.name} src={artUrl(c.image)} alt={c.name} loading="lazy" />)}</span>
                <span className="grow">{spotTitle(r.at!)}<span className="small muted">{r.at!.handSize === 1 ? 'One card' : `${r.at!.handSize} cards`} in hand</span></span>
              </a>
            ))}
          </section>
        )}
      </div>
      {allDecks && !decks?.length && <p className="muted">No {formatName(format)} decks yet. <button className="link" onClick={() => go('decks')}>Import one</button></p>}
    </div>
  );
}

function spotTitle({ game, turn, life: [you, them] }: NonNullable<Spot['at']>) {
  const score = you === them ? `${you} each` : you > them ? `ahead ${you} to ${them}` : `down ${you} to ${them}`;
  return <span>Turn {turn}{game > 1 ? ` of game ${game}` : ''}, {score}</span>;
}

function LatestRow({ m, today }: { m: HomeMatch; today: string }) {
  const tone = m.result === 'a' ? 'won' : m.result === 'b' ? 'lost' : '';
  const who = [m.aPlayer, m.bPlayer].filter(Boolean).join(' and ');
  return (
    <a className="home-row plain" href={`#/sessions/${m.sessionId}`}>
      <span className={`score ${tone}`}>{m.aWins}–{m.bWins}</span>
      <span className="grow"><span>{m.a} <span className="muted">vs</span> {m.b}</span><span className="small muted">{who ? `${who}, ${weekday(m.date, today)}` : weekday(m.date, today).replace(/^./, (c) => c.toUpperCase())}</span></span>
    </a>
  );
}

/** The event the team is testing for: how long is left, who is going, and what was played so far. */
function Ahead({ home, format }: { home: HomeView; format: string }) {
  const me = useMe();
  const e = home.event;
  const left = e ? daysBetween(home.today, e.start) : 0;
  const going = e ? Object.entries(e.people).filter(([, p]) => p === 'going').map(([n]) => n) : [];
  const maybe = e ? Object.entries(e.people).filter(([, p]) => p === 'maybe').map(([n]) => n) : [];
  // The person's own face first.
  const faces = [...going, ...maybe].sort((a, b) => Number(b === me) - Number(a === me));
  const list = (names: string[]) => (names.length < 3 ? names.join(' and ') : `${names.length} people`);
  return (
    <section className="ahead">
      <div>
        {e ? (
          <>
            <h1><a className="plain" href={`#/events/${e.id}`}>{shortEvent(e.name)} {left > 1 ? `in ${left} days` : left === 1 ? 'is tomorrow' : left === 0 ? 'starts today' : 'is on now'}</a></h1>
            <p className="muted">{[span(e), formatName(e.format)].join('. ')}.{e.listsDue && e.listsDue >= home.today ? ` Deck lists are due ${longDate(e.listsDue)}.` : ''}</p>
            {faces.length > 0
              ? <div className="ahead-who"><Avatars names={faces} size={32} /><span className="small muted">{[going.length ? `${list(going)} going` : '', maybe.length ? `${list(maybe)} maybe` : ''].filter(Boolean).join(', ')}</span></div>
              : <a className="small quiet" href={`#/events/${e.id}`}>Say if you're going</a>}
          </>
        ) : (
          <>
            <h1>{formatName(format)}</h1>
            <p className="muted">No event to test for yet. <a href="#/events">Pick one</a></p>
          </>
        )}
      </div>
      <Timeline home={home} />
    </section>
  );
}

const span = (e: Pick<TourEvent, 'start' | 'end'>) => (!e.end || e.end === e.start ? longDate(e.start) : `${longDate(e.start)} to ${e.end.slice(0, 7) === e.start.slice(0, 7) ? Number(e.end.slice(8)) : longDate(e.end)}`);

/** Matches played each day so far, then what is coming, on one line of days. */
function Timeline({ home }: { home: HomeView }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const { today, event, days } = home;
  const end = event ? addDays(event.start, 1) : today;
  const span = Math.max(1, daysBetween(days.from, end) + 1);
  const pitch = width / span, x = (d: string) => daysBetween(days.from, d) * pitch;
  const H = 150, base = 122, top = 26;
  const most = Math.max(1, ...Object.values(days.counts));
  const bar = Math.max(2, Math.min(12, pitch - 2));
  const marks = [
    { at: today, text: 'Today' },
    ...(event && event.start > today ? [{ at: event.start, text: shortEvent(event.name) }] : []),
    ...(event?.listsDue && event.listsDue > today && event.listsDue < event.start ? [{ at: event.listsDue, text: 'Lists due' }] : []),
    ...home.before.map((e) => ({ at: e.start, text: shortEvent(e.name) })),
  ];
  // Placed in order of weight. A label that would touch another goes up a row, and one with no
  // room in either row keeps only its line, which names it on hover. Dates work the same way.
  const placed: { at: string; text: string; line: number; c: number; w: number; row: number; named: boolean; dx: number; dated: boolean }[] = [];
  for (const m of marks) {
    const w = m.text.length * 7.6, line = x(m.at) + pitch / 2, c = Math.min(width - w / 2, Math.max(w / 2, line)), dx = Math.min(width - 22, line);
    const inside = (p: { c: number; w: number }, at: number) => Math.abs(p.c - at) < p.w / 2 + 5;
    const free = (row: number) => placed.every((p) => !p.named
      || (p.row === row ? Math.abs(p.c - c) > (p.w + w) / 2 + 8 : row > p.row ? !inside(p, line) : !inside({ c, w }, p.line)));
    const row = [0, 1].find(free);
    const dated = dx - 22 > 48 && placed.every((p) => !p.dated || Math.abs(p.dx - dx) > 46);
    placed.push({ ...m, line, c, w, row: row ?? 0, named: row !== undefined, dx, dated });
  }
  return (
    <div className="timeline">
      <div ref={ref} style={{ height: H }}>
        {width > 0 && (
          <svg width={width} height={H} role="img" aria-label={`${days.total} matches since ${longDate(days.from)}. ${marks.slice(1).sort((a, b) => a.at.localeCompare(b.at)).map((m) => `${m.text}, ${longDate(m.at)}`).join('. ')}`}>
            {Object.entries(days.counts).map(([d, n]) => { const h = (n / most) * (base - top - 22); return <g key={d}><title>{`${longDate(d)}: ${n} ${n === 1 ? 'match' : 'matches'}`}</title><rect x={x(d)} y={0} width={Math.max(pitch, 6)} height={base} fill="transparent" /><rect x={x(d) + (pitch - bar) / 2} y={base - h} width={bar} height={h} rx={2} className="day" /></g>; })}
            <line x1={0} x2={x(today) + pitch / 2} y1={base} y2={base} className="past" />
            <line x1={x(today) + pitch / 2} x2={width} y1={base} y2={base} className="ahead-line" />
            <text x={0} y={base + 19} className="from">{fmtDate(days.from)}</text>
            {placed.map((m) => (
              <g key={m.text + m.at}>
                <title>{`${m.text}, ${longDate(m.at)}`}</title>
                <line x1={m.line} x2={m.line} y1={m.named ? base - 44 - m.row * 18 : base - 12} y2={base} className="mark" />
                {m.named && <text x={m.c} y={base - 51 - m.row * 18} className="what">{m.text}</text>}
                {m.dated && <text x={m.dx} y={base + 19}>{fmtDate(m.at)}</text>}
              </g>
            ))}
          </svg>
        )}
      </div>
      <div className="small muted">{days.total} {days.total === 1 ? 'match' : 'matches'} since {longDate(days.from)}</div>
    </div>
  );
}
