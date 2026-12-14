import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { api } from './api.ts';

/** Hash router: "#/decks/abc" -> ["decks", "abc"]. */
export function useRoute(): string[] {
  const read = () => window.location.hash.replace(/^#\/?/, '').split('/').filter(Boolean).map(decodeURIComponent);
  const [route, setRoute] = useState(read);
  useEffect(() => {
    const on = () => setRoute(read());
    window.addEventListener('hashchange', on);
    return () => window.removeEventListener('hashchange', on);
  }, []);
  return route;
}
export const go = (...parts: string[]) => { window.location.hash = '/' + parts.map(encodeURIComponent).join('/'); };

/** Fetch on mount and when `deps` change. Returns data, error, and a reload function. */
export function useApi<T>(path: string | null, deps: unknown[] = []) {
  const [data, setData] = useState<T | undefined>();
  const [error, setError] = useState<string | undefined>();
  const [n, setN] = useState(0);
  useEffect(() => {
    if (!path) { setData(undefined); return; }
    let live = true;
    api<T>(path).then((d) => { if (live) { setData(d); setError(undefined); } }).catch((e) => live && setError(e.message));
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path, n, ...deps]);
  const reload = useCallback(() => setN((x) => x + 1), []);
  return { data, error, reload, setData };
}

const ToastCtx = createContext<(msg: string) => void>(() => {});
export const useToast = () => useContext(ToastCtx);
export function ToastProvider({ children }: { children: ReactNode }) {
  const [msg, setMsg] = useState<string | null>(null);
  const t = useRef<number | undefined>(undefined);
  const show = useCallback((m: string) => {
    setMsg(m);
    window.clearTimeout(t.current);
    t.current = window.setTimeout(() => setMsg(null), 3500);
  }, []);
  return <ToastCtx.Provider value={show}>{children}{msg && <div className="toast" role="status">{msg}</div>}</ToastCtx.Provider>;
}

export function Modal({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  useEffect(() => {
    const on = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', on);
    return () => window.removeEventListener('keydown', on);
  }, [onClose]);
  return (
    <div className="modal-bg" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="modal" role="dialog" aria-modal="true" aria-label={title}>
        <div className="bar"><h2>{title}</h2><div className="grow" /><button className="btn ghost small" onClick={onClose} aria-label="Close">Close</button></div>
        {children}
      </div>
    </div>
  );
}

export const pct = (x: number) => (Number.isFinite(x) ? `${Math.round(x * 100)}%` : '—');
export const rec = (r: { w: number; l: number; d: number }) => `${r.w}–${r.l}${r.d ? `–${r.d}` : ''}`;
export const today = () => new Date().toLocaleDateString('en-CA');
export const fmtDate = (iso: string) => {
  const d = new Date(iso.length === 10 ? iso + 'T12:00:00' : iso);
  return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
};

export function useDebounced<T>(value: T, ms = 300): T {
  const [v, setV] = useState(value);
  useEffect(() => { const t = setTimeout(() => setV(value), ms); return () => clearTimeout(t); }, [value, ms]);
  return v;
}

/** What a page is for, shown only while it has nothing in it. */
export function Explainer({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="card col" style={{ padding: '36px 44px', gap: 10, maxWidth: 900 }}>
      <div style={{ fontSize: 16, fontWeight: 500 }}>{title}</div>
      <div className="muted" style={{ lineHeight: 1.55, maxWidth: 560 }}>{children}</div>
    </div>
  );
}
