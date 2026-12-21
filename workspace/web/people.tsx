const COLORS = ['#C9A24B', '#7FA6C9', '#B58ACB', '#D98C6A', '#7DB892', '#C97F96', '#8E9BD6', '#A8B36A'];
/** The same person gets the same color on every page. */
export function personColor(name: string) {
  let h = 7;
  for (const c of name.toLowerCase()) h = (h * 31 + c.codePointAt(0)!) >>> 0;
  return COLORS[h % COLORS.length];
}

/** A person as their initial on their color. */
export function Avatar({ name, size = 28 }: { name: string; size?: number }) {
  return <span className="av" title={name} style={{ width: size, height: size, background: personColor(name), fontSize: Math.round(size * 0.42) }}>{name.trim().charAt(0).toUpperCase()}</span>;
}

export function Avatars({ names, size = 28, max = 6 }: { names: string[]; size?: number; max?: number }) {
  return <span className="avs" role="img" aria-label={names.join(', ')}>{names.slice(0, max).map((n) => <Avatar key={n} name={n} size={size} />)}</span>;
}
