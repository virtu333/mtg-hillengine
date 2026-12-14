import type { DeckColor } from './types.ts';

const NAMES: Record<string, string> = { W: 'white', U: 'blue', B: 'black', R: 'red', G: 'green' };
/** A color on 4 or fewer nonland cards is a splash: shown smaller. */
const SPLASH = 4;

/** The deck's colors as mana symbols, in WUBRG order. */
export function ColorPips({ colors, size = 13 }: { colors?: DeckColor[]; size?: number }) {
  if (!colors?.length) return null;
  const label = colors.map((c) => NAMES[c.color] + (c.cards <= SPLASH ? ' splash' : '')).join(', ');
  return (
    <span className="pips" role="img" aria-label={label} title={label}>
      {colors.map((c) => <i key={c.color} className={`ms ms-cost ms-${c.color.toLowerCase()}`} style={{ fontSize: c.cards <= SPLASH ? size * 0.7 : size }} />)}
    </span>
  );
}
