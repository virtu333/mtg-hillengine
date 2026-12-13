import { useEffect, useState } from 'react';
import { api, setAuthHandler, setToken } from './api.ts';
import { ToastProvider, useRoute } from './ui.tsx';
import { DecksPage } from './pages/Decks.tsx';
import { SessionsPage } from './pages/Sessions.tsx';
import { MatchupsPage } from './pages/Matchups.tsx';
import { GuidesPage } from './pages/Guides.tsx';
import { QuestionsPage } from './pages/Questions.tsx';
import { PacketsPage } from './pages/Packets.tsx';

const PAGES = [
  ['decks', 'Decks'],
  ['sessions', 'Sessions'],
  ['matchups', 'Matchups'],
  ['sideboarding', 'Sideboarding'],
  ['questions', 'Questions'],
  ['packets', 'Packets'],
] as const;

export function App() {
  const route = useRoute();
  const [locked, setLocked] = useState(false);
  useEffect(() => { setAuthHandler(() => setLocked(true)); }, []);
  const page = route[0] ?? 'decks';
  const id = route[1];
  if (locked) return <Login onDone={() => setLocked(false)} />;
  return (
    <ToastProvider>
      <div className="shell">
        <nav className="nav" aria-label="Main">
          <div className="brand">Clayton's Wizards</div>
          {PAGES.map(([key, label]) => <a key={key} href={`#/${key}`} className={page === key ? 'on' : ''}>{label}</a>)}
        </nav>
        <main className="main">
          {page === 'decks' && <DecksPage id={id} />}
          {page === 'sessions' && <SessionsPage id={id} />}
          {page === 'matchups' && <MatchupsPage />}
          {page === 'sideboarding' && <GuidesPage id={id} />}
          {page === 'questions' && <QuestionsPage />}
          {page === 'packets' && <PacketsPage id={id} />}
        </main>
      </div>
    </ToastProvider>
  );
}

function Login({ onDone }: { onDone: () => void }) {
  const [pw, setPw] = useState('');
  const [err, setErr] = useState('');
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setToken(pw);
    try { await api('/players'); onDone(); } catch { setErr('Wrong password.'); }
  };
  return (
    <form onSubmit={submit} style={{ maxWidth: 320, margin: '20vh auto', display: 'flex', flexDirection: 'column', gap: 12 }}>
      <h1>Clayton's Wizards</h1>
      <input className="input" type="password" aria-label="Team password" placeholder="Team password" value={pw} onChange={(e) => setPw(e.target.value)} autoFocus />
      {err && <div className="bad small">{err}</div>}
      <button className="btn primary">Enter</button>
    </form>
  );
}
