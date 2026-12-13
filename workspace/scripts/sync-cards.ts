/**
 * Downloads Scryfall's Oracle Cards bulk file and writes a slim card list to DATA_DIR/cards.json (default ./data).
 * Run: npm run cards:sync
 */
import { writeFileSync, mkdirSync, renameSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import type { CardDb, CardInfo, FormatId, Legality } from '../shared/cards.ts';

const UA = { 'User-Agent': 'hill-workspace/0.1', Accept: 'application/json' };
const FORMATS: FormatId[] = ['standard', 'pioneer', 'modern'];

function copyLimit(oracle: string): CardInfo['copyLimit'] {
  if (/A deck can have any number of cards named/i.test(oracle)) return 'any';
  const m = oracle.match(/A deck can have up to (\w+) cards named/i);
  if (m) {
    const words: Record<string, number> = { one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10 };
    return words[m[1].toLowerCase()] ?? (Number(m[1]) || undefined);
  }
  return undefined;
}

async function main() {
  const list = await (await fetch('https://api.scryfall.com/bulk-data', { headers: UA })).json();
  const meta = (list.data ?? []).find((d: any) => d.type === 'oracle_cards');
  if (!meta) throw new Error('Scryfall bulk-data list has no oracle_cards entry');
  const url: string = meta.jsonl_download_uri ?? meta.download_uri;
  console.log(`Downloading ${url}`);
  const res = await fetch(url, { headers: { 'User-Agent': UA['User-Agent'] } });
  if (!res.ok) throw new Error(`Download failed: ${res.status}`);
  let buf = Buffer.from(await res.arrayBuffer());
  if (buf[0] === 0x1f && buf[1] === 0x8b) buf = gunzipSync(buf);
  const text = buf.toString('utf8').trim();
  const raw: any[] = text.startsWith('[') ? JSON.parse(text) : text.split('\n').filter(Boolean).map((l) => JSON.parse(l));
  const cards: CardInfo[] = [];
  for (const c of raw) {
    if (c.layout === 'token' || c.layout === 'double_faced_token' || c.layout === 'emblem' || c.layout === 'art_series') continue;
    if (c.set_type === 'memorabilia' || c.set_type === 'token') continue;
    const legal: CardInfo['legal'] = {};
    let anyLegal = false;
    for (const f of FORMATS) {
      const v = c.legalities?.[f] as Legality | undefined;
      if (v) legal[f] = v;
      if (v && v !== 'not_legal') anyLegal = true;
    }
    // Keep everything printed on paper/Arena; Limited may need cards outside constructed formats.
    if (!anyLegal && !(c.games ?? []).some((g: string) => g === 'paper' || g === 'arena')) continue;
    const face0 = c.card_faces?.[0];
    const oracle = c.oracle_text ?? (c.card_faces ?? []).map((f: any) => f.oracle_text ?? '').join('\n');
    const info: CardInfo = {
      name: c.name,
      manaCost: c.mana_cost ?? face0?.mana_cost ?? '',
      cmc: c.cmc ?? 0,
      typeLine: c.type_line ?? face0?.type_line ?? '',
      colors: c.colors ?? face0?.colors ?? [],
      colorIdentity: c.color_identity ?? [],
      legal,
      set: c.set?.toUpperCase(),
      collectorNumber: c.collector_number,
      image: c.image_uris?.small ?? face0?.image_uris?.small,
    };
    const lim = copyLimit(oracle);
    if (lim !== undefined) info.copyLimit = lim;
    cards.push(info);
  }
  cards.sort((a, b) => a.name.localeCompare(b.name));
  const db: CardDb = { updatedAt: meta.updated_at, cards };
  // Same lookup as the server: CARDS_FILE, else DATA_DIR/cards.json, else ./data/cards.json.
  const dataDir = process.env.DATA_DIR ?? path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'data');
  const out = process.env.CARDS_FILE ?? path.join(dataDir, 'cards.json');
  mkdirSync(path.dirname(out), { recursive: true });
  // Write then rename, so an interrupted sync never leaves a half-written file.
  writeFileSync(`${out}.tmp`, JSON.stringify(db));
  renameSync(`${out}.tmp`, out);
  console.log(`Wrote ${cards.length} cards to ${out}`);
}

main().catch((e) => { console.error(e); process.exit(1); });
