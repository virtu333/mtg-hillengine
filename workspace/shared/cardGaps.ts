import type { DeckLists } from './decklist.ts';

/**
 * Cards the game client may not play right: Phase's own coverage report says part of their
 * rules text isn't handled. Keyed by face name in lower case (a two-faced card has a row for
 * the face that falls short), valued by that rules text. Built by
 * harness/card-trust/build_gaps.py into seed/card-gaps.json.
 */
export interface CardGapFile {
  /** What the list was built from: Phase's version and the engine/phase tree. */
  built?: Record<string, string>;
  cards: Record<string, string>;
}

/** One card in a list that may not work right, with the rules text Phase doesn't handle. */
export interface CardGap { name: string; why: string }

/** The cards of a list that may not work right in games, each once, main deck first. */
export function gapsOf(lists: Partial<DeckLists>, gaps: Record<string, string> | undefined): CardGap[] {
  if (!gaps) return [];
  const out: CardGap[] = [];
  const seen = new Set<string>();
  const names = [...(lists.main ?? []).map((e) => e.name), ...(lists.side ?? []).map((e) => e.name), ...(lists.companion ? [lists.companion] : [])];
  for (const name of names) {
    if (seen.has(name)) continue;
    seen.add(name);
    const why = name.split(' // ').map((f) => gaps[f.trim().toLowerCase()]).find(Boolean);
    if (why) out.push({ name, why });
  }
  return out;
}

/** "Wish may not work right in games.", naming up to two cards. */
export function gapLine(gaps: CardGap[]): string {
  if (!gaps.length) return '';
  const names = gaps.length <= 2 ? gaps.map((g) => g.name).join(' and ') : `${gaps[0].name} and ${gaps.length - 1} other cards`;
  return `${names} may not work right in games.`;
}
