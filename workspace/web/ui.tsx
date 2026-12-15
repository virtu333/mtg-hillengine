import { cloneElement, createContext, useCallback, useContext, useEffect, useRef, useState, type FocusEvent, type KeyboardEvent as RKeyboardEvent, type PointerEvent as RPointerEvent, type ReactElement, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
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
