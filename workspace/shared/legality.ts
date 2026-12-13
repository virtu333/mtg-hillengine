import { BASIC_LANDS, CardIndex, cardKey, type FormatId } from './cards.ts';
import { count, type DeckLists } from './decklist.ts';

export interface Issue { level: 'error' | 'warning'; message: string; card?: string }

export interface FormatRules { id: FormatId | 'limited'; label: string; minMain: number; maxSide: number | null; copyLimit: number | null }

export const FORMATS: Record<string, FormatRules> = {
  standard: { id: 'standard', label: 'Standard', minMain: 60, maxSide: 15, copyLimit: 4 },
  pioneer: { id: 'pioneer', label: 'Pioneer', minMain: 60, maxSide: 15, copyLimit: 4 },
  modern: { id: 'modern', label: 'Modern', minMain: 60, maxSide: 15, copyLimit: 4 },
  limited: { id: 'limited', label: 'Limited', minMain: 40, maxSide: null, copyLimit: null },
};

/**
 * Check a deck against a format. Card legality uses the card database's current status,
 * so it is right for an event date only if no ban or rotation falls between now and then;
 * the caller shows the database date beside the result.
 */
export function checkDeck(lists: DeckLists, format: string, index: CardIndex): Issue[] {
  const rules = FORMATS[format];
  if (!rules) return [{ level: 'error', message: `Unknown format "${format}".` }];
  const issues: Issue[] = [];
  const nMain = count(lists.main);
  const nSide = count(lists.side);
  if (nMain < rules.minMain) issues.push({ level: 'error', message: `Main deck has ${nMain} cards; ${rules.label} needs at least ${rules.minMain}.` });
  if (rules.maxSide !== null && nSide > rules.maxSide) issues.push({ level: 'error', message: `Sideboard has ${nSide} cards; the limit is ${rules.maxSide}.` });

  const totals = new Map<string, { name: string; qty: number }>();
  for (const e of [...lists.main, ...lists.side]) {
    const k = cardKey(e.name);
    const t = totals.get(k) ?? { name: e.name, qty: 0 };
    t.qty += e.qty;
    totals.set(k, t);
  }
  for (const { name, qty } of totals.values()) {
    const card = index.get(name);
    if (!card) { issues.push({ level: 'error', message: `"${name}" is not in the card database.`, card: name }); continue; }
    if (rules.id !== 'limited') {
      const status = card.legal[rules.id as FormatId] ?? 'not_legal';
      if (status === 'banned') issues.push({ level: 'error', message: `${card.name} is banned in ${rules.label}.`, card: card.name });
      else if (status !== 'legal') issues.push({ level: 'error', message: `${card.name} is not legal in ${rules.label}.`, card: card.name });
    }
    if (rules.copyLimit !== null && !BASIC_LANDS.has(card.name)) {
      const limit = card.copyLimit === 'any' ? Infinity : card.copyLimit ?? rules.copyLimit;
      if (qty > limit) issues.push({ level: 'error', message: `${qty} copies of ${card.name}; the limit is ${limit}.`, card: card.name });
    }
  }
  if (lists.companion && !lists.side.some((e) => cardKey(e.name) === cardKey(lists.companion!))) {
    issues.push({ level: 'warning', message: `Companion ${lists.companion} must also be in the sideboard.` });
  }
  return issues;
}
