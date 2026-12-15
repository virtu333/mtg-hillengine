/** Finding decks on the Decks page: a search that matches deck or card names, and colors the deck must play. */
export interface Findable {
  name: string;
  colors?: { color: string }[];
  /** Cards in the newest list: [name, main copies, side copies]. */
  cards?: [string, number, number][];
}

/**
 * Null when the deck is filtered out. Otherwise `hit` says which card matched the search, as
 * "4 Thoughtseize", "3 Thoughtseize, 1 in side" or "2 Thoughtseize in side"; unset when the deck's own name matched.
 */
export function findDeck(d: Findable, q: string, colors: string[]): { hit?: string } | null {
  if (colors.length && !colors.every((c) => d.colors?.some((x) => x.color === c))) return null;
  const s = q.trim().toLowerCase();
  if (!s || d.name.toLowerCase().includes(s)) return {};
  const hits = (d.cards ?? []).filter(([n]) => n.toLowerCase().includes(s));
  if (!hits.length) return null;
  // The closest name first: an exact match, then one that starts with the search.
  const rank = (n: string) => (n.toLowerCase() === s ? 0 : n.toLowerCase().startsWith(s) ? 1 : 2);
  const [name, main, side] = [...hits].sort((a, b) => rank(a[0]) - rank(b[0]) || b[1] + b[2] - (a[1] + a[2]))[0];
  const hit = main ? `${main} ${name}${side ? `, ${side} in side` : ''}` : `${side} ${name} in side`;
  return { hit: hits.length > 1 ? `${hit} +${hits.length - 1}` : hit };
}
