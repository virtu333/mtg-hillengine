import { serve } from '@hono/node-server';
import { serveStatic } from '@hono/node-server/serve-static';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createApp } from './app.ts';
import { Store } from './store.ts';
import { loadCards } from './cards.ts';
import { seedDecks, seedResults } from './seed.ts';
import { startBackups } from './backups.ts';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const dataDir = process.env.DATA_DIR ?? path.join(root, 'data');
mkdirSync(dataDir, { recursive: true });

const store = new Store(path.join(dataDir, 'workspace.sqlite'));
// Database copies on the data volume: at start, then every BACKUP_HOURS (24), keeping BACKUP_KEEP (14). BACKUP_HOURS=0 turns them off.
const backupHours = Number(process.env.BACKUP_HOURS ?? 24);
if (backupHours > 0) startBackups(store, { dir: process.env.BACKUP_DIR ?? path.join(dataDir, 'backups'), hours: backupHours, keep: Math.max(1, Number(process.env.BACKUP_KEEP ?? 14) || 14) });
const cards = loadCards(process.env.CARDS_FILE ?? path.join(dataDir, 'cards.json'));
// Starting decks, added once. A failure here should not keep the workspace down.
if (process.env.SEED_DECKS !== '0') {
  try { seedDecks(store, cards, path.join(root, 'seed', 'standard-meta.json')); } catch (e) { console.error('Starting decks not loaded:', e); }
}
const env = (k: string) => process.env[k]?.trim() || undefined;
const discord = env('DISCORD_CLIENT_ID') && env('DISCORD_CLIENT_SECRET')
  ? { clientId: env('DISCORD_CLIENT_ID')!, clientSecret: env('DISCORD_CLIENT_SECRET')!, guildId: env('DISCORD_GUILD_ID') }
  : undefined;
// The server's own requests (start-up seeding) authenticate with this; it never leaves the process.
const internalToken = randomUUID();
const app = createApp({
  store, cards, teamPassword: env('TEAM_PASSWORD'), voiceDir: path.join(dataDir, 'voice'), decisionsDir: path.join(dataDir, 'decisions'),
  auth: {
    discord, publicUrl: env('PUBLIC_URL'), gameUrl: env('GAME_URL'), secureCookies: 'auto', internalToken, adminToken: env('ADMIN_TOKEN'),
    // The game server checks spectator tickets with its PHASE_WORKSPACE_TOKEN, the team password.
    spectateKey: env('PHASE_SERVER_TOKEN') ?? env('TEAM_PASSWORD'),
  },
  // Blind review asks the Phase server to replay logs. Its PHASE_WORKSPACE_TOKEN is the team password.
  phase: { url: env('PHASE_SERVER_URL'), token: env('PHASE_SERVER_TOKEN') ?? env('TEAM_PASSWORD') },
});

if (process.env.NODE_ENV === 'production') {
  const dist = path.relative(process.cwd(), path.join(root, 'dist'));
  app.use('/*', serveStatic({ root: dist }));
  app.get('*', serveStatic({ path: path.join(dist, 'index.html') }));
}

// After every route is registered: a request builds the router, and no route can be added after that.
if (process.env.SEED_DECKS !== '0') {
  seedResults(app, store, cards, path.join(root, 'seed', 'results'), internalToken).catch((e) => console.error('Starting results not loaded:', e));
}

const port = Number(process.env.PORT ?? 8787);
serve({ fetch: app.fetch, port }, () => {
  console.log(`Workspace server on http://localhost:${port} (${cards.db.cards.length} cards, data in ${dataDir})`);
  if (!process.env.TEAM_PASSWORD) console.log('TEAM_PASSWORD is not set: until someone makes a profile, anyone who can reach this port can read and write.');
});
