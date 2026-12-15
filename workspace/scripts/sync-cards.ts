/**
 * Downloads Scryfall's Oracle Cards bulk file and writes a slim card list to DATA_DIR/cards.json (default ./data).
 * Run: npm run cards:sync
 */
import { writeFileSync, mkdirSync, renameSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { CARD_SCHEMA, type CardDb, type CardInfo } from '../shared/cards.ts';
import { slimCard } from '../server/slim-card.ts';

const UA = { 'User-Agent': 'hill-workspace/0.1', Accept: 'application/json' };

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
    const info = slimCard(c);
    if (info) cards.push(info);
  }
  cards.sort((a, b) => a.name.localeCompare(b.name));
  // schema first, so scripts/start.sh can read it from the head of the file.
  const db: CardDb = { schema: CARD_SCHEMA, updatedAt: meta.updated_at, cards };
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
