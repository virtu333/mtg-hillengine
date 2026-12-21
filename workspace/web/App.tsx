import { useCallback, useEffect, useRef, useState } from 'react';
import { api, isTransient, setAuthHandler } from './api.ts';
import { Login, ResetPassword, MeCtx, ProfilePage, type AuthMeta, type Me } from './auth.tsx';
import { ConnectionLine, TipProvider, ToastProvider, useHint, useRoute } from './ui.tsx';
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
import { FeedbackLink } from './feedback.tsx';
import { FormatMenu, FormatProvider } from './format.tsx';

// Sideboard guides live on each deck's page; #/sideboarding still works for old links.
// Events cover every format; the pages under the format switch show one format at a time.
const EVENTS = ['events', 'Events', 'Upcoming tournaments, who is going, and what the team tested for each.'] as const;
const PAGES = [
  ['decks', 'Decks', 'Every deck: the ones we focus on first, then the rest of the meta.'],
  ['metagame', 'Metagame', 'How much each deck is played: on MTGO, MTGGoldfish, the Arena ladder and at recent events.'],
  ['sessions', 'Matches', 'Every match the team plays, grouped into sessions.'],
  ['matchups', 'Matchups', 'How the focus decks do against the field.'],
  ['questions', 'Questions', 'What the team is testing to find out, most useful first.'],
  ['review', 'Review', 'Teammates say what they would do at a moment from a recorded game.'],
] as const;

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
      api<Me>('/auth/me').then((m) => { setMe(m); setLocked(false); }).catch((e) => { if (isTransient(e)) throw e; setMe(null); }),
    ]).then((r) => { if (r.some((x) => x.status === 'rejected')) failed(); else { tries.current = 0; setDown(false); } });
  }, []);
  useEffect(() => { setAuthHandler(() => setLocked(true)); refresh(); }, [refresh]);
  // Sign-in pages (Discord, game hand-off) land here with ?signup= or ?next=.
  // Team-password users have no cookie, so the game hand-off needs a real sign-in.
  const signingIn = /[?&](signup|next|error)=/.test(window.location.search) && (!me || !!me.legacy);
  const page = route[0] ?? 'decks';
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
        <div className="shell">
          <nav className="nav" aria-label="Main">
            <div className="brand">Clayton's Wizards' Workshop</div>
            {meta.game && <PlayLink />}
            <NavLink href={`#/${EVENTS[0]}`} on={page === 'events' || page === 'packets'} tip={EVENTS[2]}>{EVENTS[1]}</NavLink>
            <div className="divider" aria-hidden="true" />
            <FormatMenu dark />
            {PAGES.map(([key, label, tip]) => <NavLink key={key} href={`#/${key}`} on={page === key || (key === 'decks' && page === 'sideboarding')} tip={tip}>{label}</NavLink>)}
            <div className="grow" />
            {me?.name && <FeedbackLink />}
            <a href="#/profile" className={page === 'profile' ? 'on' : ''}>{me?.name ?? (me?.legacy ? 'Profile' : 'Sign in')}</a>
          </nav>
          <main className="main">
            <ConnectionLine />
            {meta.game && me?.name && (page === 'join' && id ? <JoinLink key={id} id={id} /> : <PendingJoin />)}
            {meta.game && <LobbyStrip />}
            {page === 'decks' && <DecksPage id={id} />}
            {page === 'metagame' && <MetagamePage id={id} />}
            {page === 'sessions' && <SessionsPage id={id} sub={route[2]} />}
            {page === 'matchups' && <MatchupsPage />}
            {page === 'sideboarding' && <GuidesPage id={id} />}
            {page === 'questions' && <QuestionsPage />}
            {page === 'events' && <EventsPage id={id} sub={route[2]} />}
            {page === 'packets' && <PacketsPage id={id} />}
            {page === 'review' && <ReviewPage id={id} sub={route[2]} />}
            {page === 'profile' && (me ? <ProfilePage /> : <Login meta={meta} onDone={refresh} />)}
          </main>
        </div>
       </PlayProvider>
       </FormatProvider>
       </TipProvider>
      </ToastProvider>
    </MeCtx.Provider>
  );
}

/** A nav link that says what its page is for after a moment's hover. */
function NavLink({ href, on, tip, children }: { href: string; on: boolean; tip: string; children: string }) {
  const { props, hide } = useHint(tip, { place: 'right', delay: 450 });
  return <a href={href} className={on ? 'on' : ''} {...props} onClick={hide}>{children}</a>;
}

/** Opens the Play sheet on the game an invite link named, once signed in. */
function PendingJoin() {
  const [id] = useState(() => { try { return sessionStorage.getItem(JOIN_KEY); } catch { return null; } });
  return id ? <JoinLink id={id} /> : null;
}

function PlayLink() {
  const play = usePlay();
  const waiting = useLobby().games.filter((g) => !g.mine && g.state === 'waiting').length;
  return (
    <>
      <a href="#" className="play" onClick={(e) => { e.preventDefault(); play(); }}>
        <svg width="11" height="12" viewBox="0 0 11 12" aria-hidden="true"><path d="M1 1l9 5-9 5z" fill="currentColor" /></svg>Play
      </a>
      {waiting > 0 && <a href="#" className="waiting" onClick={(e) => { e.preventDefault(); play(); }}><span className="dot" aria-hidden="true" />{waiting} waiting</a>}
    </>
  );
}
