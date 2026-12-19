import { serve } from '@hono/node-server';
import { serveStatic } from '@hono/node-server/serve-static';
import { mkdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createApp } from './app.ts';
import { Store } from './store.ts';
import { loadCards } from './cards.ts';
import { seedDecks, seedResults } from './seed.ts';
import { seedEvents } from './events.ts';
import Anthropic from '@anthropic-ai/sdk';
import { startBackups } from './backups.ts';
import { META_FORMATS, weeklyDue, type MetaRefresh } from './meta.ts';
import type { Deck } from '../shared/model.ts';
import type { CardGapFile } from '../shared/cardGaps.ts';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const dataDir = process.env.DATA_DIR ?? path.join(root, 'data');
mkdirSync(dataDir, { recursive: true });

const store = new Store(path.join(dataDir, 'workspace.sqlite'));
// Database copies on the data volume: every BACKUP_HOURS (24; at start when one is due), keeping BACKUP_KEEP (14). BACKUP_HOURS=0 turns them off.
const backupHours = Number(process.env.BACKUP_HOURS ?? 24);
if (backupHours > 0) startBackups(store, { dir: process.env.BACKUP_DIR ?? path.join(dataDir, 'backups'), hours: backupHours, keep: Math.max(1, Number(process.env.BACKUP_KEEP ?? 14) || 14) });
const cards = loadCards(process.env.CARDS_FILE ?? path.join(dataDir, 'cards.json'));
// Starting decks, added once. A failure here should not keep the workspace down.
// Other formats' starting decks are added when an admin turns their games on, and on later starts
// while they stay on (new lists in a manifest go in then).
const seedFormat = (format: string) => {
  if (process.env.SEED_DECKS === '0') return undefined;
  try { return seedDecks(store, cards, path.join(root, 'seed', `${format}-meta.json`)); } catch (e) { console.error(`Starting decks (${format}) not loaded:`, e); return undefined; }
};
seedFormat('standard');
for (const f of store.get<{ id: string; formats: string[] }>('settings', 'playFormats')?.formats ?? []) seedFormat(f);
// Cards the game client may not play right (harness/card-trust/build_gaps.py).
let cardGaps: Record<string, string> | undefined;
try { cardGaps = (JSON.parse(readFileSync(path.join(root, 'seed', 'card-gaps.json'), 'utf8')) as CardGapFile).cards; } catch { console.warn('No card gap list: decks show no "may not work right" line.'); }
const env = (k: string) => process.env[k]?.trim() || undefined;
// The big North American events, added once each.
try { const r = seedEvents(store); if (r.added.length || r.updated.length) console.log(`Events: added ${r.added.length}, updated ${r.updated.length}.`); } catch (e) { console.error('Events not seeded:', e); }
const discord = env('DISCORD_CLIENT_ID') && env('DISCORD_CLIENT_SECRET')
  ? { clientId: env('DISCORD_CLIENT_ID')!, clientSecret: env('DISCORD_CLIENT_SECRET')!, guildId: env('DISCORD_GUILD_ID') }
  : undefined;
// Starting decks' archetype links, by "format:name", so a meta refresh knows which archetype each one is.
const seedUrls = new Map<string, string>();
for (const f of ['standard-meta.json', 'modern-meta.json']) {
  try {
    const m = JSON.parse(readFileSync(path.join(root, 'seed', f), 'utf8'));
    for (const d of m.decks ?? []) if (d.name && d.url) seedUrls.set(`${m.format ?? 'standard'}:${String(d.name).toLowerCase()}`, String(d.url));
  } catch { /* no manifest */ }
}
// The server's own requests (start-up seeding) authenticate with this; it never leaves the process.
const internalToken = randomUUID();
const app = createApp({
  store, cards, teamPassword: env('TEAM_PASSWORD'), voiceDir: path.join(dataDir, 'voice'), decisionsDir: path.join(dataDir, 'decisions'),
  auth: {
    discord, publicUrl: env('PUBLIC_URL'), gameUrl: env('GAME_URL'), secureCookies: 'auto', internalToken, adminToken: env('ADMIN_TOKEN'),
    // The game server's own key. Unset, or the same as the team password: the team password stands in for it.
    gameServerToken: env('PHASE_SERVER_TOKEN') && env('PHASE_SERVER_TOKEN') !== env('TEAM_PASSWORD') ? env('PHASE_SERVER_TOKEN') : undefined,
    // The game server checks spectator tickets with its PHASE_WORKSPACE_TOKEN, the team password.
    spectateKey: env('PHASE_SERVER_TOKEN') ?? env('TEAM_PASSWORD'),
  },
  // Blind review asks the Phase server to replay logs. Its PHASE_WORKSPACE_TOKEN is the team password.
  phase: {
    url: env('PHASE_SERVER_URL'), token: env('PHASE_SERVER_TOKEN') ?? env('TEAM_PASSWORD'),
    // New Review spots per teammate per day, from the ranking of recorded games. 0 turns it off.
    queue: { perDay: Number(process.env.REVIEW_QUEUE_PER_DAY ?? 2) || 0, timeZone: env('TEAM_TIME_ZONE') ?? 'America/Los_Angeles' },
  },
  meta: { seedUrls },
  cardGaps, seedFormat,
  // Reading pasted event links and screenshots. Off without a key; spend limits are in the app.
  events: env('ANTHROPIC_API_KEY') ? { client: new Anthropic({ apiKey: env('ANTHROPIC_API_KEY') }), model: env('EVENT_READER_MODEL') } : undefined,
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

// Weekly meta shares from MTGGoldfish, for each format that has decks. META_REFRESH=0 turns it off.
if (process.env.META_REFRESH !== '0') {
  const check = async () => {
    const decks = store.all<Deck>('decks').filter((d) => !d.archived);
    for (const format of META_FORMATS) {
      if (!decks.some((d) => d.format === format)) continue;
      const last = store.all<MetaRefresh>('metaRefreshes').filter((r) => r.format === format).sort((a, b) => b.at.localeCompare(a.at))[0];
      if (!weeklyDue(last)) continue;
      const res = await app.request('/api/admin/meta-refresh', { method: 'POST', headers: { authorization: `Bearer ${internalToken}`, 'content-type': 'application/json' }, body: JSON.stringify({ format, weekly: true }) });
      const r = await res.json().catch(() => ({}));
      console.log(res.ok ? `Meta shares (${format}): ${r.updated} updated, ${r.added?.length ?? 0} added, ${r.dropped?.length ?? 0} dropped.` : `Meta shares (${format}) not updated: ${r.error ?? res.status}`);
    }
  };
  // First look a few minutes after start, then hourly; a run happens only when the last is a week old.
  setTimeout(() => { void check().catch((e) => console.error('Meta refresh:', e)); setInterval(() => void check().catch((e) => console.error('Meta refresh:', e)), 3_600_000).unref(); }, 5 * 60_000).unref();
}

// The daily Review queue: hourly, so a new day or a newly filed match is picked up within the hour.
if (env('PHASE_SERVER_URL') && Number(process.env.REVIEW_QUEUE_PER_DAY ?? 2) > 0) {
  const fill = async () => {
    const res = await app.request('/api/review/queue/fill', { method: 'POST', headers: { authorization: `Bearer ${internalToken}` } });
    const r = await res.json().catch(() => ({}));
    if (!res.ok) console.error(`Review queue not filled: ${r.error ?? res.status}`);
    else if (r.error) console.error(`Review queue stopped: ${r.error}`);
    else if (r.created || r.assigned) console.log(`Review queue: ${r.scanned} games ranked, ${r.created} spots made, ${r.assigned} handed out.`);
  };
  setTimeout(() => { void fill().catch((e) => console.error('Review queue:', e)); setInterval(() => void fill().catch((e) => console.error('Review queue:', e)), 3_600_000).unref(); }, 10 * 60_000).unref();
}

const port = Number(process.env.PORT ?? 8787);
serve({ fetch: app.fetch, port }, () => {
  console.log(`Workspace server on http://localhost:${port} (${cards.db.cards.length} cards, data in ${dataDir})`);
  if (!process.env.TEAM_PASSWORD) console.log('TEAM_PASSWORD is not set: until someone makes a profile, anyone who can reach this port can read and write.');
});
