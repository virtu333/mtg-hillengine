import type { CardInfo, FormatId, Legality } from '../shared/cards.ts';

const FORMATS: FormatId[] = ['standard', 'pioneer', 'modern'];
const LAND_TYPES = ['Plains', 'Island', 'Swamp', 'Mountain', 'Forest'];

function copyLimit(oracle: string): CardInfo['copyLimit'] {
  if (/A deck can have any number of cards named/i.test(oracle)) return 'any';
  const m = oracle.match(/A deck can have up to (\w+) cards named/i);
  if (m) {
    const words: Record<string, number> = { one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10 };
    return words[m[1].toLowerCase()] ?? (Number(m[1]) || undefined);
  }
  return undefined;
}

/**
 * What a land can fetch: "Search your library for a Plains or Island card" -> ["Plains", "Island"];
 * "...for a basic land card" -> ["basic"]. Undefined when it searches for no land.
 */
export function fetchesOf(oracle: string): string[] | undefined {
  const m = /search your library for ([^.]*?) cards?\b/i.exec(oracle);
  if (!m) return undefined;
  const what = m[1];
  const types = LAND_TYPES.filter((t) => new RegExp(`\\b${t}\\b`).test(what));
  if (types.length) return types;
  return /\bbasic land\b/i.test(what) ? ['basic'] : undefined;
}

/**
 * Whether a land always enters tapped: "This land enters tapped." yes; "...tapped unless you control a Mountain."
 * and shock lands' "If you don't, it enters tapped." no. A fetch that puts its land onto the battlefield tapped, yes.
 */
export function entersTapped(oracle: string): boolean {
  return oracle.split(/(?<=\.)\s+|\n/).some((s) => /\b(enters|onto the battlefield) (the battlefield )?tapped\b/i.test(s) && !/\bunless\b|^\s*If\b|\byou may\b/i.test(s));
}

/** One Scryfall Oracle Cards entry -> the slim record the workspace keeps, or null for cards it skips. */
export function slimCard(c: any): CardInfo | null {
  if (c.layout === 'token' || c.layout === 'double_faced_token' || c.layout === 'emblem' || c.layout === 'art_series') return null;
  if (c.set_type === 'memorabilia' || c.set_type === 'token') return null;
  const legal: CardInfo['legal'] = {};
  let anyLegal = false;
  for (const f of FORMATS) {
    const v = c.legalities?.[f] as Legality | undefined;
    if (v) legal[f] = v;
    if (v && v !== 'not_legal') anyLegal = true;
  }
  // Keep everything printed on paper/Arena; Limited may need cards outside constructed formats.
  if (!anyLegal && !(c.games ?? []).some((g: string) => g === 'paper' || g === 'arena')) return null;
  const face0 = c.card_faces?.[0];
  const oracle: string = c.oracle_text ?? (c.card_faces ?? []).map((f: any) => f.oracle_text ?? '').join('\n');
  const typeLine: string = c.type_line ?? face0?.type_line ?? '';
  const info: CardInfo = {
    name: c.name,
    manaCost: c.mana_cost ?? face0?.mana_cost ?? '',
    cmc: c.cmc ?? 0,
    typeLine,
    colors: c.colors ?? face0?.colors ?? [],
    colorIdentity: c.color_identity ?? [],
    legal,
    set: c.set?.toUpperCase(),
    collectorNumber: c.collector_number,
    image: c.image_uris?.small ?? face0?.image_uris?.small,
  };
  const lim = copyLimit(oracle);
  if (lim !== undefined) info.copyLimit = lim;
  const produces = 'WUBRG'.split('').filter((x) => (c.produced_mana ?? []).includes(x)).join('');
  if (produces) info.produces = produces;
  if (c.layout === 'modal_dfc') {
    info.mdfc = true;
    if (c.rarity === 'mythic') info.mythic = true;
  }
  if (/\bLand\b/.test(typeLine)) {
    const f = fetchesOf(oracle);
    if (f) info.fetches = f;
    if (entersTapped(oracle)) info.tapped = true;
  }
  return info;
}
