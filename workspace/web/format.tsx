import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { MeCtx } from './auth.tsx';
import { FormatDot, formatName } from './formatLook.tsx';

export { FormatDot, formatName } from './formatLook.tsx';

const KEY = 'cw.format';
const read = () => { try { return localStorage.getItem(KEY) ?? 'standard'; } catch { return 'standard'; } };

interface FormatState {
  /** The format the scoped pages (Decks, Matches, Matchups, Play) show. */
  format: string;
  /** Formats the switch offers: Standard and each one an admin turned on. */
  formats: string[];
  setFormat: (f: string) => void;
}
const FormatCtx = createContext<FormatState>({ format: 'standard', formats: ['standard'], setFormat: () => {} });
export const useFormat = () => useContext(FormatCtx);

export function FormatProvider({ children }: { children: ReactNode }) {
  const { meta } = useContext(MeCtx);
  const formats = meta?.playFormats ?? ['standard'];
  const [picked, setPicked] = useState(read);
  // A format that was turned off falls back to Standard.
  const format = formats.includes(picked) ? picked : 'standard';
  const setFormat = useCallback((f: string) => { setPicked(f); try { localStorage.setItem(KEY, f); } catch { /* storage blocked */ } }, []);
  return <FormatCtx.Provider value={{ format, formats, setFormat }}>{children}</FormatCtx.Provider>;
}

/**
 * A format menu: the current format with its dot, opening a list of the others.
 * `dark` is the nav's look; otherwise it sits in a page or sheet title.
 */
export function FormatMenu({ value, onChange, dark }: { value?: string; onChange?: (f: string) => void; dark?: boolean }) {
  const ctx = useFormat();
  const cur = value ?? ctx.format;
  const pick = onChange ?? ctx.setFormat;
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  // In the nav the list is placed against the window: on a phone the nav is a scrolling row, which
  // would clip a list placed inside it.
  const [at, setAt] = useState<{ top: number; left: number } | null>(null);
  const toggle = () => {
    const r = box.current?.getBoundingClientRect();
    setAt(dark && r ? { top: r.bottom + 6, left: Math.max(8, Math.min(r.left, window.innerWidth - 208)) } : null);
    setOpen(!open);
  };
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent | KeyboardEvent) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) setOpen(false);
    };
    const shut = () => setOpen(false);
    document.addEventListener('mousedown', close);
    document.addEventListener('keydown', close);
    // A list placed against the window would drift from its button on scroll or resize.
    window.addEventListener('resize', shut);
    box.current?.closest('.nav')?.addEventListener('scroll', shut);
    const nav = box.current?.closest('.nav');
    return () => { document.removeEventListener('mousedown', close); document.removeEventListener('keydown', close); window.removeEventListener('resize', shut); nav?.removeEventListener('scroll', shut); };
  }, [open]);
  if (ctx.formats.length < 2) return null;
  return (
    <div className={`fmenu${dark ? ' dark' : ''}`} ref={box}>
      <button type="button" className="fmenu-btn" aria-label="Format" aria-haspopup="menu" aria-expanded={open} onClick={toggle}>
        <FormatDot format={cur} /><span className="grow">{formatName(cur)}</span>
        <svg width="10" height="6" viewBox="0 0 10 6" aria-hidden="true"><path d="M1 1l4 4 4-4" stroke="currentColor" strokeWidth="1.5" fill="none" /></svg>
      </button>
      {open && (
        <div role="menu" className="fmenu-list" style={at ? { position: 'fixed', top: at.top, left: at.left } : undefined}>
          {ctx.formats.map((f) => (
            <button key={f} type="button" role="menuitemradio" aria-checked={f === cur} className={f === cur ? 'on' : ''} onClick={() => { pick(f); setOpen(false); }}>
              <FormatDot format={f} /><span className="grow">{formatName(f)}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
