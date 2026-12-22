import { cloneElement, createContext, useCallback, useContext, useEffect, useRef, useState, type FocusEvent, type KeyboardEvent as RKeyboardEvent, type PointerEvent as RPointerEvent, type ReactElement, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { api, isTransient } from './api.ts';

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

/**
 * Loads that failed for a reason a retry may fix (a deploy, a dropped connection) and are waiting
 * to try again. While any are, the page shows one line saying so, with a Retry.
 */
const retrying = new Map<number, () => void>();
const retryListeners = new Set<() => void>();
const setRetrying = (key: number, retry: (() => void) | null) => {
  if (retry) retrying.set(key, retry); else if (!retrying.delete(key)) return;
  retryListeners.forEach((l) => l());
};
let lastKey = 0;
/** Waits between automatic retries: 2 s, 4 s, 8 s, then every 15 s. */
const retryWait = (attempt: number) => Math.min(15_000, 2_000 * 2 ** attempt);

/**
 * Fetch on mount and when `deps` change. Returns data, error, and a reload function.
 * While it reloads, `data` keeps the last answer. A failure a retry may fix (5xx, no answer)
 * leaves `error` unset, keeps the last data, and tries again after a wait that starts only
 * once the failed reply is in, so requests never pile up; <ConnectionLine> tells the user.
 */
export function useApi<T>(path: string | null, deps: unknown[] = []) {
  // The data and which request it answers. A reload of the same request keeps showing it; a
  // different request (another session, another deck) shows nothing until its own answer is in,
  // so the page never offers controls for one thing while its id is already another's.
  const id = [path, ...deps.map(String)].join('\u0000');
  const [loaded, setLoaded] = useState<{ id: string; data: T | undefined }>({ id, data: undefined });
  const data = loaded.id === id ? loaded.data : undefined;
  const setData = useCallback((d: T | undefined | ((prev: T | undefined) => T | undefined)) => setLoaded((l) => ({ id: l.id, data: typeof d === 'function' ? (d as (prev: T | undefined) => T | undefined)(l.data) : d })), []);
  const [failed, setFailed] = useState<{ id: string; error: string } | null>(null);
  const error = failed?.id === id ? failed.error : undefined;
  const [n, setN] = useState(0);
  const [key] = useState(() => ++lastKey);
  const attempt = useRef(0);
  useEffect(() => {
    if (!path) { setLoaded({ id, data: undefined }); setRetrying(key, null); return; }
    let live = true;
    let timer: number | undefined;
    api<T>(path).then((d) => {
      if (!live) return;
      attempt.current = 0;
      setLoaded({ id, data: d }); setFailed(null); setRetrying(key, null);
    }).catch((e) => {
      if (!live) return;
      if (!isTransient(e)) { attempt.current = 0; setFailed({ id, error: e.message }); setRetrying(key, null); return; }
      const again = () => { window.clearTimeout(timer); setN((x) => x + 1); };
      timer = window.setTimeout(again, retryWait(attempt.current++));
      setRetrying(key, again);
    });
    return () => { live = false; window.clearTimeout(timer); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path, n, ...deps]);
  useEffect(() => () => setRetrying(key, null), [key]);
  const reload = useCallback(() => setN((x) => x + 1), []);
  return { data, error, reload, setData };
}

/** One line while loads are failing and being retried. */
export function ConnectionLine() {
  const [, bump] = useState(0);
  useEffect(() => {
    const on = () => bump((x) => x + 1);
    retryListeners.add(on);
    return () => { retryListeners.delete(on); };
  }, []);
  if (!retrying.size) return null;
  return (
    <div className="card conn-line" role="status">
      Couldn't reach the workshop. Trying again… <button className="link" onClick={() => [...retrying.values()].forEach((r) => r())}>Retry now</button>
    </div>
  );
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

/** A dialog. `sheet` opens it from the bottom on a phone, for flows used at a tournament. */
export function Modal({ title, onClose, children, sheet, wide, aside }: { title: string; onClose: () => void; children: ReactNode; sheet?: boolean; wide?: boolean; aside?: ReactNode }) {
  useEffect(() => {
    const on = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', on);
    return () => window.removeEventListener('keydown', on);
  }, [onClose]);
  // On body, so a parent's stacking context (the sticky nav) can't put page content above it.
  return createPortal(
    <div className={`modal-bg${sheet ? ' sheet' : ''}`} onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className={`modal${wide ? ' wide' : ''}`} role="dialog" aria-modal="true" aria-label={title}>
        <div className="bar"><h2>{title}</h2>{aside}<div className="grow" /><button className="btn ghost small" onClick={onClose} aria-label="Close">Close</button></div>
        {children}
      </div>
    </div>,
    document.body,
  );
}

/** A button that opens a short list of actions or links. Closes on a choice, Escape, or a click elsewhere. */
export function Menu({ label, button, className = 'btn', align = 'right', children }: { label: string; button: ReactNode; className?: string; align?: 'left' | 'right'; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') { setOpen(false); box.current?.querySelector('button')?.focus(); } };
    document.addEventListener('mousedown', away);
    document.addEventListener('keydown', key);
    return () => { document.removeEventListener('mousedown', away); document.removeEventListener('keydown', key); };
  }, [open]);
  return (
    <div className="menu" ref={box}>
      <button type="button" className={className} aria-label={label} aria-expanded={open} onClick={() => setOpen(!open)}>{button}</button>
      {open && <div className={`menu-list ${align}`} onClick={() => setOpen(false)}>{children}</div>}
    </div>
  );
}

/** Whether the page is in its phone layout (the bar at the bottom). Kept with the same width in styles.css. */
export function usePhone(): boolean {
  const [phone, setPhone] = useState(() => window.matchMedia('(max-width: 860px)').matches);
  useEffect(() => {
    const m = window.matchMedia('(max-width: 860px)');
    const on = () => setPhone(m.matches);
    m.addEventListener('change', on);
    return () => m.removeEventListener('change', on);
  }, []);
  return phone;
}

/** One of a few choices, side by side. */
export function Segments<K extends string>({ value, onChange, options, label }: { value: K; onChange: (k: K) => void; options: readonly (readonly [K, string])[]; label: string }) {
  return <div className="seg" role="group" aria-label={label}>{options.map(([k, text]) => <button key={k} type="button" aria-pressed={value === k} onClick={() => onChange(k)}>{text}</button>)}</div>;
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

type Place = 'below' | 'right';
interface TipState { text: string; x: number; y: number; place: Place }
const TipCtx = createContext<(t: TipState | null) => void>(() => {});

/** One floating tip for the whole app, drawn above modals. */
export function TipProvider({ children }: { children: ReactNode }) {
  const [tip, setTip] = useState<TipState | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  useEffect(() => {
    if (!tip || !ref.current) { setPos(null); return; }
    const w = ref.current.offsetWidth, h = ref.current.offsetHeight;
    const vw = document.documentElement.clientWidth, vh = window.innerHeight;
    let left = tip.x, top = tip.y;
    if (tip.place === 'below') left = Math.min(Math.max(8, tip.x - 12), vw - w - 8);
    else top = tip.y - h / 2;
    if (top + h > vh - 8) top = Math.max(8, vh - h - 8);
    setPos({ left, top });
  }, [tip]);
  useEffect(() => {
    if (!tip) return;
    const hide = () => setTip(null);
    window.addEventListener('scroll', hide, true);
    window.addEventListener('resize', hide);
    return () => { window.removeEventListener('scroll', hide, true); window.removeEventListener('resize', hide); };
  }, [tip]);
  return (
    <TipCtx.Provider value={setTip}>
      {children}
      {tip && <div ref={ref} className="tip" role="tooltip" id="tip" style={pos ? { left: pos.left, top: pos.top } : { left: -9999, top: 0 }}>{tip.text}</div>}
    </TipCtx.Provider>
  );
}

/**
 * Handlers that show `text` while the element is hovered or keyboard-focused.
 * Spread them on any element: a button, a link, a select.
 */
export function useHint(text: string | undefined, { place = 'below', delay = 150 }: { place?: Place; delay?: number } = {}) {
  const set = useContext(TipCtx);
  const timer = useRef<number | undefined>(undefined);
  const shown = useRef(false);
  const show = useCallback((el: Element) => {
    if (!text) return;
    const r = el.getBoundingClientRect();
    set(place === 'right' ? { text, x: r.right + 10, y: r.top + r.height / 2, place } : { text, x: r.left, y: r.bottom + 6, place });
    shown.current = true;
  }, [text, place, set]);
  const hide = useCallback(() => {
    window.clearTimeout(timer.current);
    if (shown.current) { set(null); shown.current = false; }
  }, [set]);
  useEffect(() => hide, [hide]);
  return {
    show, hide, shown,
    props: {
      onPointerEnter: (e: RPointerEvent) => {
        if (e.pointerType !== 'mouse') return;
        const el = e.currentTarget;
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => show(el), delay);
      },
      onPointerLeave: (e: RPointerEvent) => { if (e.pointerType === 'mouse') hide(); },
      onFocus: (e: FocusEvent) => { if (e.currentTarget.matches(':focus-visible')) show(e.currentTarget); },
      onBlur: hide,
      onKeyDown: (e: RKeyboardEvent) => { if (!shown.current) return; if (e.key === 'Escape') e.stopPropagation(); hide(); },
    },
  };
}

/** Hover or keyboard focus on the child (a button, a select) shows `tip`. The child's own pointer, focus and key handlers are replaced. */
export function Hint({ tip, children }: { tip?: string; children: ReactElement<Record<string, unknown>> }) {
  const { props } = useHint(tip);
  return tip ? cloneElement(children, props) : children;
}

/** A word with a one-line explanation: dotted underline, shown on hover, focus or tap. */
export function Term({ tip, children }: { tip: string; children: ReactNode }) {
  const { show, hide, shown, props } = useHint(tip, { delay: 80 });
  const ref = useRef<HTMLButtonElement>(null);
  const pointer = useRef('mouse');
  // A tap shows the tip until the next tap anywhere.
  useEffect(() => {
    const away = (e: PointerEvent) => { if (shown.current && e.pointerType !== 'mouse' && !ref.current?.contains(e.target as Node)) hide(); };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [hide, shown]);
  return (
    <button ref={ref} type="button" className="term" {...props}
      onPointerDown={(e) => { pointer.current = e.pointerType; }}
      onClick={(e) => {
        // Inside a label or a clickable row, the tap is for the tip only.
        e.preventDefault(); e.stopPropagation();
        if (pointer.current !== 'mouse' && shown.current) hide(); else show(e.currentTarget);
      }}>
      {children}<span className="sr-only">: {tip}</span>
    </button>
  );
}
