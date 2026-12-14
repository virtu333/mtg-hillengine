import { serve } from '@hono/node-server';
import { serveStatic } from '@hono/node-server/serve-static';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp } from './app.ts';
import { Store } from './store.ts';
import { loadCards } from './cards.ts';
import { seedDecks } from './seed.ts';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const dataDir = process.env.DATA_DIR ?? path.join(root, 'data');
mkdirSync(dataDir, { recursive: true });

const store = new Store(path.join(dataDir, 'workspace.sqlite'));
const cards = loadCards(process.env.CARDS_FILE ?? path.join(dataDir, 'cards.json'));
// Starting decks, added once. A failure here should not keep the workspace down.
if (process.env.SEED_DECKS !== '0') {
  try { seedDecks(store, cards, path.join(root, 'seed', 'standard-meta.json')); } catch (e) { console.error('Starting decks not loaded:', e); }
}
const app = createApp({ store, cards, teamPassword: process.env.TEAM_PASSWORD || undefined, voiceDir: path.join(dataDir, 'voice'), decisionsDir: path.join(dataDir, 'decisions') });

if (process.env.NODE_ENV === 'production') {
  const dist = path.relative(process.cwd(), path.join(root, 'dist'));
  app.use('/*', serveStatic({ root: dist }));
  app.get('*', serveStatic({ path: path.join(dist, 'index.html') }));
}

const port = Number(process.env.PORT ?? 8787);
serve({ fetch: app.fetch, port }, () => {
  console.log(`Workspace server on http://localhost:${port} (${cards.db.cards.length} cards, data in ${dataDir})`);
  if (!process.env.TEAM_PASSWORD) console.log('TEAM_PASSWORD is not set: anyone who can reach this port can read and write.');
});
