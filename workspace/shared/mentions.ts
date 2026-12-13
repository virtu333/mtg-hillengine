/**
 * Find card names in free-text notes, including the short names players use
 * ("Preacher" for Preacher of the Schism, "Ral" for Ral, Monsoon Mage).
 */

// First words that are too common to stand for a card on their own.
const COMMON = new Set(['about', 'after', 'again', 'black', 'blood', 'cards', 'first', 'great', 'light', 'never', 'other', 'power', 'right', 'storm', 'their', 'there', 'thing', 'think', 'which', 'while', 'white', 'would', 'should', 'could', 'might', 'early', 'every', 'force', 'grand', 'heart', 'night', 'party', 'sword', 'house', 'world', 'magic', 'still', 'start', 'turns', 'board', 'games', 'match', 'lands', 'spell', 'spells', 'creature', 'removal', 'strike', 'attack', 'blocker', 'token', 'tokens']);

const norm = (s: string) => s.toLowerCase().normalize('NFKD').replace(/[̀-ͯ]/g, '').replace(/[’`]/g, "'");
const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export interface Matcher { name: string; re: RegExp }

/**
 * Build matchers for a set of card names. Besides the full name, a card answers to the part
 * before a comma ("Ral" for Ral, Monsoon Mage), and to its first or last word when that word is
 * long, not a common word, and no other card in the set uses it. The part before a comma wins
 * over another card's first word ("Sheoldred" is Sheoldred, the Apocalypse, not Sheoldred's Edict).
 */
export function cardMatchers(names: string[]): Matcher[] {
  const unique = [...new Set(names)];
  const all = unique.map((name) => {
    const full = norm(name.split(' // ')[0]);
    const strong = new Set<string>();
    const weak = new Set<string>();
    const beforeComma = full.split(',')[0].trim();
    if (beforeComma !== full && beforeComma.length >= 3) strong.add(beforeComma);
    const words = full.split(/[\s,]+/).filter(Boolean).map((w) => w.replace(/'s$/, ''));
    if (words.length > 1) {
      for (const w of [words[0], words.at(-1)!]) if (w.length >= 5 && !COMMON.has(w) && !strong.has(w)) weak.add(w);
    }
    return { name, full, strong, weak };
  });
  const count = (key: 'strong' | 'weak') => {
    const m = new Map<string, number>();
    for (const a of all) for (const x of a[key]) m.set(x, (m.get(x) ?? 0) + 1);
    return m;
  };
  const strongOwners = count('strong'), weakOwners = count('weak');
  const fulls = new Set(all.map((a) => a.full));
  return all.map(({ name, full, strong, weak }) => {
    const usable = [full,
      ...[...strong].filter((x) => strongOwners.get(x) === 1 && !fulls.has(x)),
      ...[...weak].filter((x) => !strongOwners.has(x) && weakOwners.get(x) === 1 && !fulls.has(x))];
    usable.sort((a, b) => b.length - a.length);
    return { name, re: new RegExp(`(^|[^a-z0-9])(${usable.map(esc).join('|')})(e?s)?(?![a-z0-9])`, 'i') };
  });
}

/** Split notes into sentences or lines, the unit we quote back. */
export function sentences(text: string): string[] {
  return text.split(/\n+|(?<=[.!?;])\s+/).map((s) => s.trim()).filter(Boolean);
}

/** For each card, the sentences of `text` that mention it. */
export function findMentions(text: string, matchers: Matcher[]): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const s of sentences(text)) {
    const n = norm(s);
    for (const m of matchers) if (m.re.test(n)) { const l = out.get(m.name) ?? []; l.push(s); out.set(m.name, l); }
  }
  return out;
}
