import { useCallback, useEffect, useState } from 'react';
import { api, ApiError, setAuthHandler } from './api.ts';
import { Login, MeCtx, ProfilePage, type AuthMeta, type Me } from './auth.tsx';
import { ToastProvider, useRoute } from './ui.tsx';
import { DecksPage } from './pages/Decks.tsx';
import { SessionsPage } from './pages/Sessions.tsx';
import { MatchupsPage } from './pages/Matchups.tsx';
import { GuidesPage } from './pages/Guides.tsx';
import { QuestionsPage } from './pages/Questions.tsx';
import { PacketsPage } from './pages/Packets.tsx';
import { PlayProvider, usePlay } from './play.tsx';
import { ReviewPage } from './pages/Review.tsx';

// Sideboard guides live on each deck's page; #/sideboarding still works for old links.
const PAGES = [
  ['decks', 'Decks'],
  ['sessions', 'Matches'],
  ['matchups', 'Matchups'],
  ['questions', 'Questions'],
  ['packets', 'Events'],
  ['review', 'Review'],
] as const;

export function App() {
  const route = useRoute();
  const [locked, setLocked] = useState(false);
  const [me, setMe] = useState<Me | null | undefined>(undefined);
  const [meta, setMeta] = useState<AuthMeta | null>(null);
  const refresh = useCallback(() => {
    // Without meta, assume sign-in is needed rather than show a blank page.
    api<AuthMeta>('/meta').then(setMeta).catch(() => setMeta({ authRequired: true, discord: false, game: null }));
    api<Me>('/auth/me').then((m) => { setMe(m); setLocked(false); }).catch((e) => { setMe(null); if (!(e instanceof ApiError && e.status === 401)) return; });
  }, []);
  useEffect(() => { setAuthHandler(() => setLocked(true)); refresh(); }, [refresh]);
  // Sign-in pages (Discord, game hand-off) land here with ?signup= or ?next=.
  // Team-password users have no cookie, so the game hand-off needs a real sign-in.
  const signingIn = /[?&](signup|next|error)=/.test(window.location.search) && (!me || !!me.legacy);
  const page = route[0] ?? 'decks';
  const id = route[1];
  if (me === undefined || !meta) return null;
  if (locked || signingIn || (meta.authRequired && !me)) return <Login meta={meta} onDone={refresh} />;
  return (
    <MeCtx.Provider value={{ me, meta, refresh }}>
      <ToastProvider>
       <PlayProvider>
        <div className="shell">
          <nav className="nav" aria-label="Main">
            <div className="brand">Clayton's Wizards</div>
            {meta.game && <PlayLink />}
            {PAGES.map(([key, label]) => <a key={key} href={`#/${key}`} className={page === key || (key === 'decks' && page === 'sideboarding') ? 'on' : ''}>{label}</a>)}
            <div className="grow" />
            <a href="#/profile" className={page === 'profile' ? 'on' : ''}>{me?.name ?? (me?.legacy ? 'Profile' : 'Sign in')}</a>
          </nav>
          <main className="main">
            {page === 'decks' && <DecksPage id={id} />}
            {page === 'sessions' && <SessionsPage id={id} />}
            {page === 'matchups' && <MatchupsPage />}
            {page === 'sideboarding' && <GuidesPage id={id} />}
            {page === 'questions' && <QuestionsPage />}
            {page === 'packets' && <PacketsPage id={id} />}
            {page === 'review' && <ReviewPage id={id} sub={route[2]} />}
            {page === 'profile' && (me ? <ProfilePage /> : <Login meta={meta} onDone={refresh} />)}
          </main>
        </div>
       </PlayProvider>
      </ToastProvider>
    </MeCtx.Provider>
  );
}

function PlayLink() {
  const play = usePlay();
  return (
    <a href="#" className="play" onClick={(e) => { e.preventDefault(); play(); }}>
      <svg width="11" height="12" viewBox="0 0 11 12" aria-hidden="true"><path d="M1 1l9 5-9 5z" fill="currentColor" /></svg>Play
    </a>
  );
}
