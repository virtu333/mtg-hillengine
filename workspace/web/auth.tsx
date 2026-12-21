import { createContext, useContext, useEffect, useState } from 'react';
import { api } from './api.ts';
import { fmtDate, rec, useApi, useToast } from './ui.tsx';
import { TableReports } from './reports.tsx';
import { FormatDot, formatName } from './formatLook.tsx';

export interface Me { id?: string; name?: string; admin?: boolean; discord?: string | null; password?: boolean; legacy?: boolean }
export interface AuthMeta { authRequired: boolean; discord: boolean; game: string | null; playFormats?: string[] }

export const MeCtx = createContext<{ me: Me | null; meta: AuthMeta | null; refresh: () => void }>({ me: null, meta: null, refresh: () => {} });
export const useMe = () => useContext(MeCtx).me;

const params = () => new URLSearchParams(window.location.search);

/** After signing in: back to the game client hand-off, or into the workspace. */
function leave(onDone: () => void) {
  const next = params().get('next');
  if (next && /^\/(?![/\\])/.test(next) && !/[\x00-\x1f\x7f]/.test(next)) { window.location.href = next; return; }
  if (window.location.search) window.history.replaceState(null, '', '/' + window.location.hash);
  onDone();
}

export function Login({ meta, onDone }: { meta: AuthMeta | null; onDone: () => void }) {
  const [mode, setMode] = useState<'in' | 'up' | 'discord'>(params().get('signup') === 'discord' ? 'discord' : 'in');
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [invite, setInvite] = useState('');
  const [pending, setPending] = useState<{ discordName: string; needsInvite: boolean } | null>(null);
  const urlError = params().get('error');
  const [err, setErr] = useState(urlError === 'disabled' ? 'This profile is turned off.' : urlError ? 'Discord sign-in did not work. Try again.' : '');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (mode !== 'discord') return;
    api<{ discordName: string; name: string; needsInvite: boolean }>('/auth/pending')
      .then((p) => { setPending(p); setName(p.name); })
      .catch(() => { setMode('in'); setErr('Discord sign-in timed out. Try again.'); });
  }, [mode]);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErr(''); setBusy(true);
    try {
      if (mode === 'in') await api('/auth/login', { body: { name, password } });
      else await api('/auth/signup', { body: { name, invite, ...(mode === 'up' ? { password } : {}) } });
      leave(onDone);
    } catch (e: any) { setErr(mode === 'in' && e.status === 401 ? `${e.message} If you forgot it, an admin can send you a reset link.` : e.message); } finally { setBusy(false); }
  };
  const next = params().get('next');
  const discordHref = `/api/auth/discord${next ? `?next=${encodeURIComponent(next)}` : ''}`;
  const swap = (m: typeof mode) => { setMode(m); setErr(''); };

  return (
    <form onSubmit={submit} style={{ maxWidth: 320, margin: '18vh auto', display: 'flex', flexDirection: 'column', gap: 12 }}>
      <h1>Clayton's Wizards' Workshop</h1>
      {mode === 'discord' && pending && <div className="small muted">Discord: {pending.discordName}</div>}
      <input className="input" aria-label="Name" placeholder="Name" autoComplete="username" value={name} onChange={(e) => setName(e.target.value)} maxLength={20} autoFocus />
      {mode !== 'discord' && <input className="input" type="password" aria-label="Password" placeholder="Password" autoComplete={mode === 'in' ? 'current-password' : 'new-password'} value={password} onChange={(e) => setPassword(e.target.value)} />}
      {(mode === 'up' || (mode === 'discord' && pending?.needsInvite)) && <input className="input" aria-label="Invite code" placeholder="Invite code" value={invite} onChange={(e) => setInvite(e.target.value)} />}
      {err && <div className="bad small">{err}</div>}
      <button className="btn primary" disabled={busy}>{mode === 'in' ? 'Sign in' : 'Make profile'}</button>
      {mode === 'in' && meta?.discord && <a className="btn" href={discordHref} style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', textDecoration: 'none', color: 'inherit' }}>Sign in with Discord</a>}
      <div className="small">
        {mode === 'in' ? <button type="button" className="link" onClick={() => swap('up')}>New here? Make a profile</button>
          : <button type="button" className="link" onClick={() => swap('in')}>Back to sign in</button>}
      </div>
    </form>
  );
}

/** Where an admin's reset link lands (#/reset/<token>): pick a new password. */
export function ResetPassword({ token }: { token: string }) {
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => { api<{ name: string }>('/auth/reset', { body: { token } }).then((r) => setName(r.name)).catch((e) => setErr(e.message)); }, [token]);
  const submit = async (e: React.FormEvent) => {
    e.preventDefault(); setErr(''); setBusy(true);
    // replace: the used link should not stay in the browser's history.
    try { await api('/auth/reset', { body: { token, password } }); localStorage.removeItem('cw.token'); window.location.replace('/#/decks'); window.location.reload(); } catch (e: any) { setErr(e.message); setBusy(false); }
  };
  return (
    <form onSubmit={submit} style={{ maxWidth: 320, margin: '18vh auto', display: 'flex', flexDirection: 'column', gap: 12 }}>
      <h1>New password</h1>
      {name && <>
        <input className="input" aria-label="Name" autoComplete="username" value={name} readOnly />
        <input className="input" type="password" aria-label="New password" placeholder="New password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus />
      </>}
      {err && <div className="bad small">{err}</div>}
      {name && <button className="btn primary" disabled={busy || !password}>Save and sign in</button>}
      <div className="small"><a href="#/decks">Back to sign in</a></div>
    </form>
  );
}

interface Stats {
  matches: { w: number; l: number; d: number }; counted: { w: number; l: number; d: number }; games: { w: number; l: number; d: number };
  byDeck: { deckId: string; name: string; matches: { w: number; l: number; d: number } }[];
  recent: { id: string; date: string; deck?: string; opponent?: string; opponentPlayer?: string; result: 'w' | 'l' | 'd'; score: string; mode: string }[];
}

export function ProfilePage() {
  const { me, meta, refresh } = useContext(MeCtx);
  if (!me?.id) {
    return (
      <>
        <h1>Profile</h1>
        <div className="card" style={{ maxWidth: 520 }}>
          <p>You're in with the team password. Make a profile so your stops and results follow you.</p>
          <button className="btn primary" onClick={async () => { await api('/auth/logout', { method: 'POST' }).catch(() => {}); localStorage.removeItem('cw.token'); window.location.reload(); }}>Make a profile</button>
        </div>
        {me?.legacy && <Admin />}
      </>
    );
  }
  return (
    <>
      <div className="bar"><h1>{me.name}</h1><div className="grow" />
        <button className="btn" onClick={async () => { await api('/auth/logout', { method: 'POST' }); localStorage.removeItem('cw.token'); window.location.href = '/'; }}>Sign out</button>
      </div>
      <div className="row">
        <Record id={me.id} />
        <SignIn me={me} meta={meta} refresh={refresh} />
      </div>
      <div className="row" style={{ marginTop: 24 }}><NotesKeys /></div>
      {me.admin ? <Admin /> : <div className="row" style={{ marginTop: 24 }}><Invites admin={false} /></div>}
    </>
  );
}

function Record({ id }: { id: string }) {
  const { data } = useApi<Stats>(`/players/${id}/stats`);
  if (!data) return null;
  const RES = { w: 'Won', l: 'Lost', d: 'Drew' };
  return (
    <div className="card" style={{ flex: '2 1 420px' }}>
      <h2>Record</h2>
      {!data.recent.length ? <div className="muted">No matches yet.</div> : (
        <>
          <div className="bar" style={{ gap: 32, marginBottom: 16 }}>
            <div><div className="small muted">Matches</div>{rec(data.matches)}</div>
            <div><div className="small muted">Counted</div>{rec(data.counted)}</div>
            <div><div className="small muted">Games</div>{rec(data.games)}</div>
          </div>
          <table className="t">
            <thead><tr><th>Deck</th><th>Matches</th></tr></thead>
            <tbody>{data.byDeck.map((d) => <tr key={d.deckId}><td>{d.name}</td><td>{rec(d.matches)}</td></tr>)}</tbody>
          </table>
          <table className="t" style={{ marginTop: 16 }}>
            <thead><tr><th>Date</th><th>Deck</th><th>Opponent</th><th>Result</th></tr></thead>
            <tbody>{data.recent.map((m) => (
              <tr key={m.id}><td>{fmtDate(m.date)}</td><td>{m.deck ?? ''}</td><td>{m.opponent ?? ''}{m.opponentPlayer ? <span className="muted"> · {m.opponentPlayer}</span> : null}</td><td>{RES[m.result]} {m.score}</td></tr>
            ))}</tbody>
          </table>
        </>
      )}
    </div>
  );
}

function SignIn({ me, meta, refresh }: { me: Me; meta: AuthMeta | null; refresh: () => void }) {
  const [current, setCurrent] = useState('');
  const [pw, setPw] = useState('');
  const [err, setErr] = useState(params().get('error') === 'discord-taken' ? 'That Discord account is on another profile.' : '');
  const toast = useToast();
  const savePw = async (e: React.FormEvent) => {
    e.preventDefault(); setErr('');
    try { await api('/auth/me/password', { body: { current, password: pw } }); setCurrent(''); setPw(''); toast('Password saved'); refresh(); } catch (e: any) { setErr(e.message); }
  };
  const unlink = async () => { try { await api('/auth/me/discord/unlink', { method: 'POST' }); refresh(); } catch (e: any) { setErr(e.message); } };
  return (
    <div className="card" style={{ flex: '1 1 280px', display: 'flex', flexDirection: 'column', gap: 12 }}>
      <h2>Sign-in</h2>
      {meta?.discord && (
        <div className="bar">
          <span>Discord{me.discord ? `: ${me.discord}` : ''}</span><div className="grow" />
          {me.discord ? <button className="btn small" onClick={unlink}>Unlink</button> : <a className="btn small" href="/api/auth/discord?link=1" style={{ display: 'inline-flex', alignItems: 'center', textDecoration: 'none', color: 'inherit' }}>Link</a>}
        </div>
      )}
      <form onSubmit={savePw} style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
        {me.password && <input className="input" type="password" aria-label="Current password" placeholder="Current password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} />}
        <input className="input" type="password" aria-label="New password" placeholder={me.password ? 'New password' : 'Password'} autoComplete="new-password" value={pw} onChange={(e) => setPw(e.target.value)} />
        <button className="btn" disabled={!pw}>{me.password ? 'Change password' : 'Set password'}</button>
      </form>
      {err && <div className="bad small">{err}</div>}
    </div>
  );
}

type NotesKey = { id: string; label: string; createdAt: string; lastUsedAt: string | null };

/** Personal keys that let a player's own LLM read the team's notes. The key is shown once. */
function NotesKeys() {
  const keys = useApi<NotesKey[]>('/auth/notes-keys');
  const [label, setLabel] = useState('');
  const [made, setMade] = useState<{ key: string; label: string } | null>(null);
  const [err, setErr] = useState('');
  const create = async (e: React.FormEvent) => {
    e.preventDefault(); setErr('');
    try { const k = await api<NotesKey & { key: string }>('/auth/notes-keys', { body: { label } }); setMade({ key: k.key, label: k.label }); setLabel(''); keys.reload(); } catch (e: any) { setErr(e.message); }
  };
  const revoke = async (id: string) => { setErr(''); try { await api(`/auth/notes-keys/${id}`, { method: 'DELETE' }); keys.reload(); } catch (e: any) { setErr(e.message); } };
  const mono = { fontFamily: 'monospace', userSelect: 'all' as const, wordBreak: 'break-all' as const };
  return (
    <div className="card" style={{ flex: '1 1 420px', display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div className="bar"><h2>LLM access</h2><div className="grow" /><a className="link small" href="/api/auth/notes/export?as=md">Download notes</a></div>
      <div className="small muted">A key lets your own Claude or ChatGPT read the team's notes, as you see them. It can't change anything.</div>
      {made && (
        <div className="small" style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
          <div>Copy now. It won't be shown again.</div>
          <div className="muted">Key</div>
          <div style={mono}>{made.key}</div>
          <div className="muted">Claude Code</div>
          <div style={mono}>{`claude mcp add --transport http team-notes ${window.location.origin}/api/notes/mcp --header "Authorization: Bearer ${made.key}"`}</div>
          <div className="muted">Other apps: MCP server {`${window.location.origin}/api/notes/mcp`} with the header Authorization: Bearer and the key.</div>
          <div><button className="link small" onClick={() => setMade(null)}>Done</button></div>
        </div>
      )}
      {!!keys.data?.length && (
        <table className="t"><tbody>{keys.data.map((k) => (
          <tr key={k.id}><td>{k.label}</td><td className="muted small">{k.lastUsedAt ? `used ${fmtDate(k.lastUsedAt)}` : 'not used yet'}</td>
            <td style={{ textAlign: 'right' }}><button className="link small" onClick={() => void revoke(k.id)}>Revoke</button></td></tr>
        ))}</tbody></table>
      )}
      <form className="bar" style={{ gap: 8 }} onSubmit={create}>
        <input className="input" aria-label="Key name" placeholder="Name, e.g. Claude" maxLength={40} value={label} onChange={(e) => setLabel(e.target.value)} />
        <button className="btn small">New key</button>
      </form>
      {err && <div className="bad small">{err}</div>}
    </div>
  );
}

type FormatCheck = {
  plan: { matches: { toWrite: unknown[]; review: unknown[] }; studies: { toWrite: unknown[]; review: unknown[] }; sessions: { toWrite: unknown[]; review: unknown[] } };
  reconciliation: { ok: boolean; differences: string[] };
  snapshot?: string;
};

/** Writes down the format of records from before matches carried one. Shown only while there is something to write or review. */
function MatchFormats() {
  const check = useApi<FormatCheck>('/admin/formats');
  const [done, setDone] = useState<FormatCheck | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const d = check.data;
  if (!d && !done) return null;
  const p = d?.plan;
  const writes = p ? p.matches.toWrite.length + p.studies.toWrite.length + p.sessions.toWrite.length : 0;
  const review = p ? p.matches.review.length + p.studies.review.length + p.sessions.review.length : 0;
  if (!done && !writes && !review && d?.reconciliation.ok) return null;
  const write = async () => {
    setBusy(true); setErr('');
    try { setDone(await api<FormatCheck>('/admin/formats/backfill', { method: 'POST' })); check.reload(); } catch (e: any) { setErr(e.message); } finally { setBusy(false); }
  };
  return (
    <div className="card" style={{ flex: '1 1 280px' }}>
      <h2>Match formats</h2>
      {done ? (
        <div className="small">Written: {done.plan.matches.toWrite.length} matches, {done.plan.studies.toWrite.length} simulated studies, {done.plan.sessions.toWrite.length} day sessions. {done.reconciliation.ok ? 'Standard results unchanged.' : done.reconciliation.differences.join(' ')}{done.snapshot && <div className="muted">Snapshot: {done.snapshot}</div>}</div>
      ) : p && (
        <>
          <div className="small">{p.matches.toWrite.length} matches, {p.studies.toWrite.length} simulated studies and {p.sessions.toWrite.length} day sessions from before formats. {d!.reconciliation.ok ? 'Standard results stay the same.' : d!.reconciliation.differences.join(' ')}{review ? ` ${review} need a look first.` : ''}</div>
          {!!writes && <div className="bar" style={{ marginTop: 8 }}><button className="btn small" disabled={busy} onClick={write}>Write formats</button></div>}
        </>
      )}
      {err && <div className="bad small">{err}</div>}
    </div>
  );
}

function Invites({ admin }: { admin: boolean }) {
  const invites = useApi<{ id: string; createdBy: string; expiresAt: string; joined?: string[] }[]>('/auth/invites');
  const [days, setDays] = useState('7');
  const [err, setErr] = useState('');
  const act = (fn: () => Promise<unknown>, reload: () => void) => async () => { setErr(''); try { await fn(); reload(); } catch (e: any) { setErr(e.message); } };
  return (
    <div className="card" style={{ flex: '1 1 280px' }}>
      <div className="bar"><h2>Invites</h2><div className="grow" />{admin && <select className="select" style={{ height: 32, marginRight: 8 }} aria-label="Lasts" value={days} onChange={(e) => setDays(e.target.value)}>
        {[['1', '1 day'], ['7', '1 week'], ['30', '30 days']].map(([v, l]) => <option key={v} value={v}>{l}</option>)}
      </select>}<button className="btn small" onClick={act(() => api(admin ? `/auth/invites?days=${days}` : '/auth/invites', { method: 'POST' }), invites.reload)}>New invite</button></div>
      {!invites.data?.length ? <div className="muted small">{admin ? 'No open invites. Anyone with a code can join until it expires.' : 'Anyone with your code can join for 3 days.'}</div> : (
        <table className="t"><tbody>{invites.data.map((i) => (
          <tr key={i.id}><td style={{ fontFamily: 'monospace', userSelect: 'all' }}>{i.id}</td><td className="muted small">until {fmtDate(i.expiresAt)}</td>
            <td className="muted small" title={i.joined?.join(', ')}>{i.joined?.length ? `${i.joined.length} joined` : ''}</td>
            <td style={{ textAlign: 'right' }}><button className="link small" onClick={act(() => api(`/auth/invites/${i.id}`, { method: 'DELETE' }), invites.reload)}>Revoke</button></td></tr>
        ))}</tbody></table>
      )}
      {err && <div className="bad small">{err}</div>}
    </div>
  );
}

/** Which formats teammates can play. Standard is always on; turning another on adds its meta decks once. */
function PlayFormats() {
  const { meta, refresh } = useContext(MeCtx);
  const on = meta?.playFormats ?? ['standard'];
  const [busy, setBusy] = useState('');
  const [msg, setMsg] = useState('');
  const toggle = async (format: string) => {
    setBusy(format); setMsg('');
    try {
      const r = await api<{ seeded: { added: string[] } | null }>('/admin/play-formats', { method: 'PUT', body: { format, on: !on.includes(format) } });
      if (r.seeded?.added.length) setMsg(`Added ${r.seeded.added.length} ${formatName(format)} decks.`);
      refresh();
    } catch (e: any) { setMsg(e.message); } finally { setBusy(''); }
  };
  return (
    <div className="card" style={{ flex: '1 1 240px' }}>
      <h2>Formats</h2>
      <table className="t"><tbody>
        <tr><td><FormatDot format="standard" /> Standard</td><td className="small muted" style={{ textAlign: 'right' }}>On</td></tr>
        {['modern', 'pioneer'].map((f) => (
          <tr key={f}><td><FormatDot format={f} /> {formatName(f)}</td><td style={{ textAlign: 'right' }}>
            <button className="link small" disabled={!!busy} onClick={() => void toggle(f)}>{on.includes(f) ? 'Turn off' : 'Turn on'}</button>
          </td></tr>
        ))}
      </tbody></table>
      {msg && <div className="small muted">{msg}</div>}
    </div>
  );
}

function Admin() {
  const people = useApi<{ id: string; name: string; admin: boolean; disabled: boolean; discord: string | null }[]>('/auth/accounts');
  const me = useMe();
  const [err, setErr] = useState('');
  const [reset, setReset] = useState<{ name: string; url: string } | null>(null);
  const act = (fn: () => Promise<unknown>, reload: () => void) => async () => { setErr(''); try { await fn(); reload(); } catch (e: any) { setErr(e.message); } };
  return (
    <div className="row" style={{ marginTop: 24 }}>
      <Invites admin />
      <PlayFormats />
      <MatchFormats />
      <div className="card" style={{ flex: '2 1 420px' }}>
        <h2>People</h2>
        <table className="t"><tbody>{people.data?.map((p) => (
          <tr key={p.id} style={p.disabled ? { color: 'var(--muted)' } : undefined}>
            <td>{p.name}</td><td className="small muted">{p.discord ? `Discord: ${p.discord}` : ''}</td>
            <td style={{ textAlign: 'right' }}>{p.id !== me?.id && (
              <span className="bar" style={{ gap: 12, justifyContent: 'flex-end' }}>
                {!p.disabled && <button className="link small" onClick={act(async () => { const r = await api<{ path: string }>(`/auth/accounts/${p.id}/reset`, { method: 'POST' }); setReset({ name: p.name, url: window.location.origin + r.path }); }, () => {})}>Reset password</button>}
                <button className="link small" onClick={act(() => api(`/auth/accounts/${p.id}`, { method: 'PATCH', body: { admin: !p.admin } }), people.reload)}>{p.admin ? 'Remove admin' : 'Make admin'}</button>
                <button className="link small" onClick={act(() => api(`/auth/accounts/${p.id}`, { method: 'PATCH', body: { disabled: !p.disabled } }), people.reload)}>{p.disabled ? 'Turn on' : 'Turn off'}</button>
              </span>
            )}{p.id === me?.id && <span className="small muted">{p.admin ? 'Admin' : ''}</span>}</td>
          </tr>
        ))}</tbody></table>
        {reset && (
          <div className="small col" style={{ gap: 4, marginTop: 8 }}>
            <div>Send this link to {reset.name}. It works once, for 24 hours, and won't be shown again.</div>
            <div style={{ fontFamily: 'monospace', userSelect: 'all', wordBreak: 'break-all' }}>{reset.url}</div>
            <div><button className="link small" onClick={() => setReset(null)}>Done</button></div>
          </div>
        )}
        {err && <div className="bad small">{err}</div>}
      </div>
      <TableReports />
    </div>
  );
}
