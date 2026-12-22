import { useCallback, useEffect, useRef, useState } from 'react';
import { api, isTransient, setAuthHandler } from './api.ts';
import { Login, ResetPassword, MeCtx, ProfilePage, type AuthMeta, type Me } from './auth.tsx';
import { ConnectionLine, Menu, Modal, TipProvider, ToastProvider, useHint, useRoute } from './ui.tsx';
import { Avatar, setPeople } from './people.tsx';
import { HomePage } from './pages/Home.tsx';
import { DecksPage } from './pages/Decks.tsx';
import { SessionsPage } from './pages/Sessions.tsx';
import { MatchupsPage } from './pages/Matchups.tsx';
import { GuidesPage } from './pages/Guides.tsx';
import { QuestionsPage } from './pages/Questions.tsx';
import { PacketsPage } from './pages/Packets.tsx';
import { EventsPage } from './pages/Events.tsx';
import { MetagamePage } from './pages/Metagame.tsx';
import { JOIN_KEY, JoinLink, LobbyStrip, PlayProvider, useLobby, usePlay } from './play.tsx';
import { ReviewPage } from './pages/Review.tsx';
import { FeedbackBox } from './feedback.tsx';
import { FormatMenu, FormatProvider, useFormat } from './format.tsx';

// Sideboard guides live on each deck's page; #/sideboarding still works for old links.
const PAGES = [
  ['decks', 'Decks', 'Every deck: the ones we focus on first, then the rest of the meta.'],
  ['metagame', 'Metagame', 'How much each deck is played: on MTGO, MTGGoldfish, the Arena ladder and at recent events.'],
  ['sessions', 'Matches', 'Every match the team plays, grouped into sessions.'],
  ['matchups', 'Matchups', 'How the focus decks do against the field.'],
  ['questions', 'Questions', 'What the team is testing to find out, most useful first.'],
  ['review', 'Review', 'Teammates say what they would do at a moment from a recorded game.'],
  ['events', 'Events', 'Upcoming tournaments, who is going, and what the team tested for each.'],
] as const;
/** The menu entry a page belongs to. */
const under = (page: string) => (page === 'sideboarding' ? 'decks' : page === 'packets' ? 'events' : page);

export function App() {
  const route = useRoute();
  const [locked, setLocked] = useState(false);
  const [me, setMe] = useState<Me | null | undefined>(undefined);
  const [meta, setMeta] = useState<AuthMeta | null>(null);
  // The first load can land on a deploy (502). Then say so and try again, rather than show the
  // sign-in page to someone who is signed in.
  const [down, setDown] = useState(false);
  const tries = useRef(0);
  const timer = useRef<number | undefined>(undefined);
  const refresh = useCallback(() => {
    window.clearTimeout(timer.current);
    const failed = () => { setDown(true); timer.current = window.setTimeout(refresh, Math.min(15_000, 2_000 * 2 ** tries.current++)); };
    Promise.allSettled([
      // Without meta, assume sign-in is needed rather than show a blank page.
      api<AuthMeta>('/meta').then(setMeta).catch((e) => { if (isTransient(e)) throw e; setMeta({ authRequired: true, discord: false, game: null }); }),
      api<{ name: string; createdAt: string }[]>('/players').then((ps) => setPeople([...ps].sort((a, b) => a.createdAt.localeCompare(b.createdAt)).map((p) => p.name))).catch(() => { /* colors fall back to the name */ }),
      api<Me>('/auth/me').then((m) => { setMe(m); setLocked(false); }).catch((e) => { if (isTransient(e)) throw e; setMe(null); }),
    ]).then((r) => { if (r.some((x) => x.status === 'rejected')) failed(); else { tries.current = 0; setDown(false); } });
  }, []);
  useEffect(() => { setAuthHandler(() => setLocked(true)); refresh(); }, [refresh]);
  // Sign-in pages (Discord, game hand-off) land here with ?signup= or ?next=.
  // Team-password users have no cookie, so the game hand-off needs a real sign-in.
  const signingIn = /[?&](signup|next|error)=/.test(window.location.search) && (!me || !!me.legacy);
  const page = route[0] ?? 'home';
  const id = route[1];
  // An invite link (#/join/<id>) is kept for after a sign-in that leaves the page (Discord).
  if (page === 'join' && id) { try { sessionStorage.setItem(JOIN_KEY, id); } catch { /* storage blocked */ } }
  if (me === undefined || !meta) {
    return down ? <div className="card conn-line" role="status" style={{ margin: 24 }}>Couldn't reach the workshop. Trying again… <button className="link" onClick={refresh}>Retry now</button></div> : null;
  }
  if (page === 'reset' && id) return <ResetPassword key={id} token={id} />;
  if (locked || signingIn || (meta.authRequired && !me)) return <Login meta={meta} onDone={refresh} />;
  return (
    <MeCtx.Provider value={{ me, meta, refresh }}>
      <ToastProvider>
       <TipProvider>
       <FormatProvider>
       <PlayProvider>
          <TopNav page={page} me={me ?? null} game={!!meta.game} />
          <main className="main">
            <ConnectionLine />
            {meta.game && me?.name && (page === 'join' && id ? <JoinLink key={id} id={id} /> : <PendingJoin />)}
            {meta.game && <LobbyStrip page={page} />}
            {page === 'home' && <HomePage />}
            {page === 'decks' && <DecksPage id={id} tab={route[2]} at={route[3]} />}
            {page === 'metagame' && <MetagamePage id={id} />}
            {page === 'sessions' && <SessionsPage id={id} sub={route[2]} />}
            {page === 'matchups' && <MatchupsPage key={`${id ?? ''}/${route[2] ?? ''}`} deck={id} opp={route[2]} />}
            {page === 'sideboarding' && <GuidesPage id={id} />}
            {page === 'questions' && <QuestionsPage />}
            {page === 'events' && <EventsPage id={id} sub={route[2]} />}
            {page === 'packets' && <PacketsPage id={id} />}
            {page === 'review' && <ReviewPage id={id} sub={route[2]} />}
            {page === 'profile' && (me ? <ProfilePage /> : <Login meta={meta} onDone={refresh} />)}
          </main>
          <TabBar page={page} me={me ?? null} game={!!meta.game} />
       </PlayProvider>
       </FormatProvider>
       </TipProvider>
      </ToastProvider>
    </MeCtx.Provider>
  );
}

interface BarProps { page: string; me: Me | null; game: boolean }

function TopNav({ page, me, game }: BarProps) {
  const [feedback, setFeedback] = useState(false);
  return (
    <nav className="nav" aria-label="Main">
      <a href="#/home" className="brand" aria-label="Clayton's Wizards' Workshop, home" aria-current={page === 'home' ? 'page' : undefined}><span className="full">Clayton's Wizards' Workshop</span><span className="short">Workshop</span></a>
      <FormatMenu dark />
      {PAGES.map(([key, label, tip]) => <NavLink key={key} href={`#/${key}`} on={under(page) === key} tip={tip}>{label}</NavLink>)}
      <div className="grow" />
      {game && <Waiting />}
      {game && <PlayButton />}
      {me?.name ? (
        <Menu className="face" label={`${me.name}: profile and feedback`} button={<Avatar name={me.name} size={32} />}>
          <a href="#/profile">Profile</a>
          <button onClick={() => setFeedback(true)}>Feedback</button>
        </Menu>
      ) : <a href="#/profile" className={`nav-link${page === 'profile' ? ' on' : ''}`}>{me?.legacy ? 'Profile' : 'Sign in'}</a>}
      {feedback && <FeedbackBox onClose={() => setFeedback(false)} />}
    </nav>
  );
}

const ICONS = {
  home: 'M3 10.5 12 3l9 7.5M5.5 9v11h13V9M10 20v-6h4v6',
  decks: 'M8 3h11v15H8zM8 6H5v15h11v-3',
  matches: 'M4 6h16M4 12h16M4 18h16',
  more: 'M5 12h.01M12 12h.01M19 12h.01',
};
const Icon = ({ d, dots }: { d: string; dots?: boolean }) => <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={dots ? 3 : 1.7} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={d} /></svg>;

/** Phone: the bar at the bottom. Pages without a place of their own are under More. */
function TabBar({ page, me, game }: BarProps) {
  const [more, setMore] = useState(false);
  const [feedback, setFeedback] = useState(false);
  const { format } = useFormat();
  const at = under(page);
  const tab = (key: string, label: string, d: string) => <a href={`#/${key}`} className={at === key ? 'on' : ''} aria-current={at === key ? 'page' : undefined}><Icon d={d} />{label}</a>;
  const inMore = !['home', 'decks', 'sessions'].includes(at);
  const close = () => setMore(false);
  return (
    <>
      <nav className="tabbar" aria-label="Main">
        {tab('home', 'Home', ICONS.home)}
        {tab('decks', 'Decks', ICONS.decks)}
        {game ? <PlayButton dot /> : <span />}
        {tab('sessions', 'Matches', ICONS.matches)}
        <button className={inMore ? 'on' : ''} aria-haspopup="dialog" onClick={() => setMore(true)}><Icon d={ICONS.more} dots />More</button>
      </nav>
      {more && (
        <Modal title="More" onClose={close} sheet aside={<FormatMenu key={format} />}>
          <nav className="more-links" aria-label="More pages" onClick={(e) => { if ((e.target as Element).closest('a')) close(); }}>
            {PAGES.filter(([key]) => key !== 'decks' && key !== 'sessions').map(([key, label]) => <a key={key} href={`#/${key}`} className={at === key ? 'on' : ''}>{label}</a>)}
            <a href="#/profile" className={at === 'profile' ? 'on' : ''}>{me?.name ? `Profile (${me.name})` : me?.legacy ? 'Profile' : 'Sign in'}</a>
            {me?.name && <a href="#" onClick={(e) => { e.preventDefault(); setFeedback(true); }}>Feedback</a>}
          </nav>
        </Modal>
      )}
      {feedback && <FeedbackBox onClose={() => setFeedback(false)} />}
    </>
  );
}

/** A nav link that says what its page is for after a moment's hover. */
function NavLink({ href, on, tip, children }: { href: string; on: boolean; tip: string; children: string }) {
  const { props, hide } = useHint(tip, { delay: 450 });
  return <a href={href} className={`nav-link${on ? ' on' : ''}`} aria-current={on ? 'page' : undefined} {...props} onClick={hide}>{children}</a>;
}

/** Opens the Play sheet on the game an invite link named, once signed in. */
function PendingJoin() {
  const [id] = useState(() => { try { return sessionStorage.getItem(JOIN_KEY); } catch { return null; } });
  return id ? <JoinLink id={id} /> : null;
}

const useWaiting = () => useLobby().games.filter((g) => !g.mine && g.state === 'waiting');

/** `dot` marks the button while a teammate is waiting (the phone bar, which has no room for the words). */
function PlayButton({ dot }: { dot?: boolean }) {
  const play = usePlay();
  const n = useWaiting().length;
  return <a href="#" className="play" aria-label={dot && n ? `Play, ${n} waiting` : undefined} onClick={(e) => { e.preventDefault(); play(); }}>Play{dot && n > 0 && <span className="dot" aria-hidden="true" />}</a>;
}

function Waiting() {
  const play = usePlay();
  const games = useWaiting();
  if (!games.length) return null;
  return <a href="#" className="waiting" onClick={(e) => { e.preventDefault(); play(games.length === 1 ? { joinId: games[0].id } : undefined); }}><span className="dot" aria-hidden="true" />{games.length === 1 ? `${games[0].host} is waiting` : `${games.length} waiting`}</a>;
}
