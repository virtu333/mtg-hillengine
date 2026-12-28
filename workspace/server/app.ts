import { Hono, type Context } from 'hono';
import { createHash, randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { createGunzip, gzipSync } from 'node:zlib';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { cardMatchers, findMentions } from '../shared/mentions.ts';
import type { CardIndex, CardInfo } from '../shared/cards.ts';
import { canonicalDeck, diffDecks, exportArena, exportMtgo, mergeDecks, parseDecklist, resolveNames, count, type DeckLists } from '../shared/decklist.ts';
import { checkDeck, FORMATS } from '../shared/legality.ts';
import { compileGuide, type GuideBranch } from '../shared/guide.ts';
import { LOBBY_CODE, PLAYABLE_FORMATS, PLAY_READS, PLAY_STYLES, phaseDeckName, phaseStartUrl, playableInPhase } from '../shared/phase.ts';
import { gapsOf } from '../shared/cardGaps.ts';
import { buildMatrix, matchMode, matchResult, opponentDeckId, resolveFormats, sessionFormat } from '../shared/analytics.ts';
import { entryProblems, validateGameRecord, type GameRecord } from '../shared/engine.ts';
import { boardMode, buildSimMatrix, validateSimReport, type SimReport, type SimStudy } from '../shared/sim.ts';
import { buildOutsideMatrix, validateOutsideReport, type OutsideReport, type OutsideStudy } from '../shared/outside.ts';
import { isFocus, LOSS_REASONS, type PinChange, questionScore, type Game, type GameNote, type TableReport, type VoiceNote, type Deck, type DeckVersion, type Guide, type GuideSave, type Match, type Packet, type Player, type Question, questionFormat, type Session, type SessionMode, type PlayIntent, type OpenGame, type LobbyEntry, type GameInProgress, ASSIST_MODES, type AssistMode } from '../shared/model.ts';
import type { Store } from './store.ts';
import { describePage, featuredDeckId, GOLDFISH, manualWait, META_FORMATS, parseMetagame, planRefresh, weeklyDue, type Archetype, type MetaRefresh } from './meta.ts';
import { AuthError, mountAuth, publicPlayer, type AuthOptions } from './auth.ts';
import { applyFormatBackfill, planFormatBackfill, reconcileStandard } from './formats.ts';
import { writeFileAtomic } from './files.ts';
import { mountReviews, type PhaseReviewOptions } from './reviews.ts';
import { canWatchReplay, deletedPhaseMatchOf, mountReplays, REPLAY_ACCESS } from './replays.ts';
import { mountEvents, type EventReaderOptions } from './events.ts';
import { mountHands } from './hands.ts';
import { mountNotes, mountNotesKeys } from './notes.ts';
import { deckArt } from '../shared/deckArt.ts';
import { buildHome } from '../shared/home.ts';
import { mountMetagame, VidereCache } from './metagame.ts';
import { LIST_DAYS, mtgoLists, mtgoNote, mtgoShares, NEWER_AFTER_DAYS, planMtgo, sameDeckAs, untouched, type MtgoList } from './mtgo.ts';
import { daysBefore, matchName, type MetaName, type VidereRow } from '../shared/metagame.ts';
import { teamDay } from './day.ts';
import { eventVariant, type TourEvent } from '../shared/events.ts';

export interface AppOptions {
  store: Store;
  cards: CardIndex;
  teamPassword?: string;
  /** Discord sign-in, the public URLs, cookie settings. See server/auth.ts. */
  auth?: Omit<AuthOptions, 'store' | 'teamPassword'>;
  /** Where voice note audio is kept. Voice notes are off without it. */
  voiceDir?: string;
  /** Where engine decision logs (training data) are kept. Off without it. */
  decisionsDir?: string;
  /** The Phase server that replays logs for blind review (server/reviews.ts). */
  phase?: PhaseReviewOptions;
  /** Meta share refresh: how to fetch a page, and each starting deck's archetype link by "format:lowercase name". */
  meta?: { fetchText?: (url: string) => Promise<string>; seedUrls?: Map<string, string>; /** Pins the Metagame page's date (tests). */ today?: () => string };
  /** Reading pasted event links and screenshots with Claude (server/events.ts). Off without a client. */
  events?: EventReaderOptions;
  /** Cards the game client may not play right, by lower-case face name (shared/cardGaps.ts). */
  cardGaps?: Record<string, string>;
  /** Adds a format's starting decks when an admin turns its games on (server/seed.ts). */
  seedFormat?: (format: string) => unknown;
}

const now = () => new Date().toISOString();
// eslint-disable-next-line @typescript-eslint/no-explicit-any
async function readJson(c: { req: { json: () => Promise<unknown> } }): Promise<any> {
  try { const b = await c.req.json(); return b && typeof b === 'object' ? b : {}; } catch { throw new HttpError(400, 'Body must be JSON.'); }
}
const MODES: SessionMode[] = ['exploration', 'counted', 'controlled', 'rehearsal', 'ladder', 'tournament'];
const MAX_AUDIO = 25 * 1024 * 1024;
const MAX_DECISION_LOG = 64 * 1024 * 1024;
/** Largest bot-game log text the workspace will decompress to read its header and end line. */
const MAX_BOT_LOG_TEXT = 256 * 1024 * 1024;
/** How much of a bot-game log's start and end is kept while it streams through, to find its first and last lines. */
const BOT_LOG_EDGE = 4 * 1024 * 1024;

/**
 * The first and last lines of a log, read without holding it all: gzip is decompressed as a stream
 * (so a big log never blocks the server), keeping only its start and its tail.
 */
async function logEnds(sent: Buffer, gzipped: boolean): Promise<{ first: string; last: string }> {
  const edges = (head: Buffer, tail: Buffer) => {
    const first = head.toString('utf8').split('\n').find((l) => l.trim()) ?? '';
    const last = tail.toString('utf8').split('\n').filter((l) => l.trim()).at(-1) ?? '';
    return { first, last };
  };
  if (!gzipped) return edges(sent.subarray(0, BOT_LOG_EDGE), sent.subarray(-BOT_LOG_EDGE));
  return new Promise((resolve, reject) => {
    const gunzip = createGunzip();
    let head = Buffer.alloc(0);
    let tail = Buffer.alloc(0);
    let total = 0;
    gunzip.on('data', (chunk: Buffer) => {
      total += chunk.length;
      if (total > MAX_BOT_LOG_TEXT) {
        gunzip.destroy(new Error('too large'));
        return;
      }
      if (head.length < BOT_LOG_EDGE) head = Buffer.concat([head, chunk.subarray(0, BOT_LOG_EDGE - head.length)]);
      tail = Buffer.concat([tail, chunk]);
      if (tail.length > 2 * BOT_LOG_EDGE) tail = tail.subarray(-BOT_LOG_EDGE);
    });
    gunzip.on('error', reject);
    gunzip.on('end', () => resolve(edges(head, tail.subarray(-BOT_LOG_EDGE))));
    gunzip.end(sent);
  });
}

export function deckHash(lists: DeckLists) {
  return createHash('sha256').update(canonicalDeck(lists)).digest('hex');
}

class HttpError extends Error { constructor(public status: number, message: string) { super(message); } }
const bad = (msg: string) => new HttpError(400, msg);
const notFound = (what: string) => new HttpError(404, `${what} not found.`);

export function createApp({ store, cards, teamPassword, auth, voiceDir, decisionsDir, phase, meta, events, cardGaps, seedFormat }: AppOptions) {
  const app = new Hono();
  if (voiceDir) mkdirSync(voiceDir, { recursive: true });
  if (decisionsDir) mkdirSync(decisionsDir, { recursive: true });

  app.onError((err, c) => {
    if (err instanceof HttpError || err instanceof AuthError) return c.json({ error: err.message }, err.status as 400);
    console.error(err);
    return c.json({ error: 'Server error.' }, 500);
  });

  const { guard, authRequired } = mountAuth(app, { ...auth, store, teamPassword });
  /** Formats teammates can play in the game client: Standard, and each one an admin turned on. */
  const playFormats = (): string[] => {
    const on = store.get<{ id: string; formats: string[] }>('settings', 'playFormats')?.formats ?? [];
    return PLAYABLE_FORMATS.filter((f) => f === 'standard' || on.includes(f));
  };
  app.get('/api/meta', (c) => c.json({ cardsUpdatedAt: cards.db.updatedAt, cardCount: cards.db.cards.length, authRequired: authRequired(), discord: !!auth?.discord, game: auth?.gameUrl ?? null, formats: Object.values(FORMATS), playFormats: playFormats(), voice: !!voiceDir }));
  // Notes keys sign their own requests and reach nothing else, so they are checked before the guard.
  mountNotes(app, { store });
  app.use('/api/*', guard);
  mountNotesKeys(app, { store });

  // ---------- helpers ----------
  /** The format's deck size bounds, which every guide check uses: freeze, packets and display. */
  const boundsOf = (deck?: Deck) => { const f = FORMATS[deck?.format ?? 'standard'] ?? FORMATS.standard; return { minMain: f.minMain, maxSide: f.maxSide }; };
  const cleanEntries = (es: unknown, where: string): GuideBranch['ins'] => {
    if (!Array.isArray(es)) throw bad(`${where} must be a list.`);
    return es.map((e: any) => {
      if (!e || typeof e.name !== 'string' || !e.name.trim() || !Number.isInteger(e.qty) || e.qty <= 0) throw bad(`${where} needs a card name and a positive count.`);
      return { name: e.name, qty: e.qty };
    });
  };
  const cleanBranches = (brs: unknown): GuideBranch[] => {
    if (!Array.isArray(brs)) throw bad('branches must be a list.');
    return brs.map((br: any) => {
      if (!br || typeof br !== 'object') throw bad('Each matchup must be an object.');
      const side = br.side ?? 'either';
      if (!['play', 'draw', 'either'].includes(side)) throw bad('Side must be play, draw or either.');
      return {
        id: typeof br.id === 'string' && br.id ? br.id : store.newId(),
        opponent: typeof br.opponent === 'string' ? br.opponent : '',
        side,
        condition: typeof br.condition === 'string' && br.condition.trim() ? br.condition : undefined,
        ins: cleanEntries(br.ins ?? [], 'ins'),
        outs: cleanEntries(br.outs ?? [], 'outs'),
        note: typeof br.note === 'string' && br.note ? br.note : undefined,
      };
    });
  };
  const versionsOf = (deckId: string) => store.all<DeckVersion>('versions').filter((v) => v.deckId === deckId).sort((a, b) => a.number - b.number);
  /** Newest version on a line: the main line by default, or the named variant. */
  const latestOf = (deckId: string, variant?: string) => versionsOf(deckId).filter((v) => (v.variant ?? '') === (variant ?? '')).at(-1);
  /**
   * Newest version of each variant, keyed by variant name. A variant whose newest version was
   * made main is left out: main already carries that list, so Play and the game client offer it once.
   */
  const variantTips = (deckId: string) => {
    const vs = versionsOf(deckId);
    const tips = new Map<string, DeckVersion>();
    for (const v of vs) if (v.variant) tips.set(v.variant, v);
    for (const [name, tip] of tips) if (vs.some((m) => !m.variant && m.parentId === tip.id)) tips.delete(name);
    return tips;
  };
  const mustGet = <T>(col: Parameters<Store['get']>[0], id: unknown, what: string) => {
    // A missing or non-string id from a request body is a 404, not a database error.
    const d = typeof id === 'string' ? store.get<T>(col, id) : undefined;
    if (!d) throw notFound(what);
    return d;
  };
  /** The format of the deck a version belongs to. */
  const formatOfVersion = (versionId?: string) => (versionId ? store.get<Deck>('decks', store.get<DeckVersion>('versions', versionId)?.deckId ?? '')?.format : undefined);
  const formatLabel = (format?: string) => (format && Object.hasOwn(FORMATS, format) ? FORMATS[format].label : format ?? 'unknown');
  /**
   * Every match with its format. Matches stored before matches carried one get the format their
   * decks agree on (the backfill in server/formats.ts writes the same thing down); a match whose
   * decks disagree has none and counts in no format until settled.
   */
  const allMatches = () => resolveFormats(store.all<Match>('matches'), store.all<DeckVersion>('versions'), store.all<Deck>('decks'));
  const formatOfMatch = (m: Match) => m.format ?? resolveFormats([m], store.all<DeckVersion>('versions'), store.all<Deck>('decks'))[0].format;
  const cardMap = (lists: DeckLists[]) => {
    const out: Record<string, CardInfo> = {};
    for (const l of lists) for (const e of [...l.main, ...l.side]) { const ci = cards.get(e.name); if (ci) out[e.name] = ci; }
    return out;
  };
  const listsFromBody = (body: any): { lists: DeckLists; unreadable: string[]; unknown: string[]; source: DeckVersion['source'] } => {
    if (typeof body.text === 'string') {
      const p = parseDecklist(body.text);
      const r = resolveNames(p, cards);
      const source = /^\s*(deck|companion)\s*$/im.test(body.text) || /\([A-Z0-9]{2,6}\)\s*\d/.test(body.text) ? 'arena' : 'mtgo';
      return { lists: { main: r.main, side: r.side, companion: r.companion }, unreadable: p.unreadable, unknown: r.unknown, source };
    }
    if (Array.isArray(body.main)) {
      const problems = entryProblems(body);
      if (problems.length) throw bad(problems[0]);
      const r = resolveNames({ main: body.main, side: body.side ?? [], companion: body.companion }, cards);
      return { lists: { main: r.main, side: r.side, companion: r.companion }, unreadable: [], unknown: r.unknown, source: 'edit' };
    }
    throw bad('Send a decklist as "text", or as "main" and "side" arrays.');
  };
  /**
   * Add a version to a deck's main line or to a named variant. Numbers are unique per deck,
   * so "v6" always means one list. The new version starts with a copy of its parent's guide.
   */
  const addVersion = (deck: Deck, lists: DeckLists, notes: string, source: DeckVersion['source'], createdBy?: string, opts: { variant?: string; parentId?: string } = {}): DeckVersion => {
    const variant = opts.variant?.trim() || undefined;
    const tip = latestOf(deck.id, variant);
    const hash = deckHash(lists);
    if (tip && tip.hash === hash) throw new HttpError(409, `No changes from v${tip.number}.`);
    const parent = opts.parentId ? mustGet<DeckVersion>('versions', opts.parentId, 'Version') : tip ?? (variant ? latestOf(deck.id) : undefined);
    if (parent && parent.deckId !== deck.id) throw bad('That version belongs to another deck.');
    const number = versionsOf(deck.id).reduce((m, x) => Math.max(m, x.number), 0) + 1;
    const v: DeckVersion = { id: store.newId(), deckId: deck.id, number, parentId: parent?.id, hash, ...lists, notes: notes ?? '', source, ...(variant ? { variant } : {}), createdBy, createdAt: now() };
    store.put('versions', v);
    const guide = parent && store.all<Guide>('guides').filter((g) => g.deckVersionId === parent.id).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))[0];
    if (guide) store.put('guides', { id: store.newId(), deckVersionId: v.id, branches: structuredClone(guide.branches), frozen: false, createdAt: now(), updatedAt: now() } satisfies Guide);
    return v;
  };
  /**
   * One deck per name in a format (names compared trimmed and ignoring case, archived decks included),
   * so results, guides and matchup numbers never split between two decks that look the same.
   */
  const checkDeckName = (name: string, format: string, self?: string) => {
    const want = name.trim().toLowerCase();
    const clash = store.all<Deck>('decks').find((d) => d.id !== self && (d.format ?? 'standard') === format && d.name.trim().toLowerCase() === want);
    if (clash) throw new HttpError(409, `There is already a ${formatLabel(format)} deck named "${clash.name}"${clash.archived ? ' (archived)' : ''}.`);
  };
  /**
   * Engine and simulator records match decks by a hash of their card names, which needs the card
   * database to spell names the way the registered lists do. Without it, a record would register
   * duplicate decks; refuse it for now (503), and the sender tries again later.
   */
  const needCards = () => {
    if (!cards.db.cards.length) throw new HttpError(503, 'The card database is not loaded yet. Try again in a few minutes.');
  };
  /** Colors of a list's nonland cards, most-used first, with how many cards carry each. */
  const colorsOf = (lists?: DeckLists) => {
    const n = new Map<string, number>();
    for (const e of lists?.main ?? []) {
      const ci = cards.get(e.name);
      if (!ci || /\bLand\b/.test(ci.typeLine)) continue;
      for (const col of ci.colors) n.set(col, (n.get(col) ?? 0) + e.qty);
    }
    return ['W', 'U', 'B', 'R', 'G'].filter((col) => n.has(col)).map((col) => ({ color: col, cards: n.get(col)! }));
  };
  const artOf = (deck: Deck, latest?: DeckLists) => deckArt(deck, latest?.main ?? [], (n) => cards.get(n));
  /** Every card in a list with its main and side copies, for finding decks by card on the Decks page. */
  const cardCounts = (lists?: DeckLists): [string, number, number][] => {
    const n = new Map<string, [number, number]>();
    for (const [zone, i] of [['main', 0], ['side', 1]] as const) {
      for (const e of lists?.[zone] ?? []) { const x = n.get(e.name) ?? [0, 0]; x[i] += e.qty; n.set(e.name, x); }
    }
    return [...n].map(([name, [m, sd]]) => [name, m, sd]);
  };
  const versionView = (v: DeckVersion, deck: Deck) => {
    const parent = v.parentId ? store.get<DeckVersion>('versions', v.parentId) : undefined;
    return { ...v, checksum: v.hash.slice(0, 12), mainCount: count(v.main), sideCount: count(v.side), issues: checkDeck(v, deck.format, cards), gaps: gapsOf(v, cardGaps), diff: parent ? diffDecks(parent, v) : [] };
  };
  /** The time of a change to a guide: always after it was started, since `blankGuide` tells a changed guide by that. */
  const changedAt = (g: Guide) => { const t = now(); return t > g.createdAt ? t : new Date(Date.parse(g.createdAt) + 1).toISOString(); };
  /** A guide nobody has written in yet: never changed since it was started, with no swaps or notes. */
  const blankGuide = (g: Guide) => !g.frozen && g.updatedAt === g.createdAt && g.branches.every((b) => !b.ins.length && !b.outs.length && !b.note?.trim() && !b.condition?.trim() && (b.opponent === 'unknown' || !b.opponent.trim()));
  const guideView = (g: Guide) => {
    const v = store.get<DeckVersion>('versions', g.deckVersionId);
    const deck = v && store.get<Deck>('decks', v.deckId);
    const latest = v && latestOf(v.deckId, v.variant);
    return {
      ...g,
      deck: deck ? { id: deck.id, name: deck.name } : undefined,
      version: v ? { id: v.id, number: v.number } : undefined,
      stale: !!(latest && v && latest.id !== v.id),
      compiled: v ? compileGuide(v, g.branches, boundsOf(deck)) : null,
    };
  };

  // ---------- cards ----------
  app.get('/api/cards/search', (c) => c.json(cards.search(c.req.query('q') ?? '', 12)));

  // ---------- players ----------
  app.get('/api/players', (c) => c.json(store.all<Player>('players').map(publicPlayer)));
  app.post('/api/players', async (c) => {
    const { name } = await readJson(c);
    if (!name?.trim()) throw bad('Name is required.');
    const existing = store.all<Player>('players').find((p) => p.name.toLowerCase() === name.trim().toLowerCase());
    if (existing) return c.json(publicPlayer(existing));
    return c.json(publicPlayer(store.put('players', { id: store.newId(), name: name.trim(), createdAt: now() })), 201);
  });

  /** A player's own record: every complete match they played, from their side. */
  app.get('/api/players/:id/stats', (c) => {
    const p = mustGet<Player>('players', c.req.param('id'), 'Player');
    const lc = p.name.toLowerCase();
    const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
    const versions = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
    const decks = new Map(store.all<Deck>('decks').map((d) => [d.id, d]));
    const rec = () => ({ w: 0, l: 0, d: 0 });
    const all = rec(), counted = rec(), games = rec();
    const byDeck = new Map<string, { deckId: string; name: string; matches: ReturnType<typeof rec> }>();
    const recent: { id: string; date: string; deck?: string; opponent?: string; opponentPlayer?: string; result: 'w' | 'l' | 'd'; score: string; mode: SessionMode }[] = [];
    const mine = store.all<Match>('matches').filter((m) => m.complete && (m.aPlayer?.toLowerCase() === lc || m.bPlayer?.toLowerCase() === lc));
    for (const m of mine) {
      const side = m.aPlayer?.toLowerCase() === lc ? 'a' : 'b';
      const winner = matchResult(m);
      const r: 'w' | 'l' | 'd' = winner === 'draw' ? 'd' : winner === side ? 'w' : 'l';
      const mode = matchMode(m, sessions);
      all[r]++;
      if (mode !== 'exploration') counted[r]++;
      for (const g of m.games) games[g.winner === 'draw' ? 'd' : g.winner === side ? 'w' : 'l']++;
      const myDeckId = side === 'a' ? versions.get(m.aVersionId)?.deckId : (m.bVersionId && versions.get(m.bVersionId)?.deckId) || m.bDeckId;
      const oppDeckId = side === 'a' ? opponentDeckId(m, versions) : versions.get(m.aVersionId)?.deckId;
      if (myDeckId) {
        const e = byDeck.get(myDeckId) ?? { deckId: myDeckId, name: decks.get(myDeckId)?.name ?? 'Unknown deck', matches: rec() };
        e.matches[r]++;
        byDeck.set(myDeckId, e);
      }
      const won = m.games.filter((g) => g.winner === side).length, lost = m.games.filter((g) => g.winner !== side && g.winner !== 'draw').length;
      recent.push({ id: m.id, date: (sessions.get(m.sessionId)?.date ?? m.createdAt).slice(0, 10), deck: myDeckId && decks.get(myDeckId)?.name, opponent: oppDeckId && decks.get(oppDeckId)?.name, opponentPlayer: side === 'a' ? m.bPlayer : m.aPlayer, result: r, score: `${won}-${lost}`, mode });
    }
    recent.sort((x, y) => y.date.localeCompare(x.date));
    return c.json({ player: publicPlayer(p), matches: all, counted, games, byDeck: [...byDeck.values()].sort((x, y) => (y.matches.w + y.matches.l + y.matches.d) - (x.matches.w + x.matches.l + x.matches.d)), recent: recent.slice(0, 20) });
  });

  // ---------- decks ----------
  app.post('/api/parse', async (c) => {
    const body = await readJson(c);
    const { lists, unreadable, unknown, source } = listsFromBody(body);
    const format = body.format ?? 'standard';
    return c.json({ ...lists, unreadable, unknown, source, mainCount: count(lists.main), sideCount: count(lists.side), issues: checkDeck(lists, format, cards), cards: cardMap([lists]) });
  });

  /** A variant's cards that may not work right in games, when it has any. */
  const variantGaps = (v: DeckVersion) => { const g = gapsOf(v, cardGaps); return g.length ? { gaps: g.map((x) => x.name) } : {}; };
  app.get('/api/decks', (c) => {
    const matches = store.all<Match>('matches');
    const decks = store.all<Deck>('decks').map((d) => {
      const latest = latestOf(d.id);
      const lv = latest && versionView(latest, d);
      const onLatest = latest ? matches.filter((m) => m.aVersionId === latest.id || m.bVersionId === latest.id).length : 0;
      return { ...d, latest: lv && { id: lv.id, number: lv.number, checksum: lv.checksum, createdAt: lv.createdAt, createdBy: lv.createdBy, mainCount: lv.mainCount, sideCount: lv.sideCount, errors: lv.issues.filter((i) => i.level === 'error').length, firstIssue: lv.issues[0]?.message, gaps: lv.gaps.map((g) => g.name) }, matchesOnLatest: onLatest, colors: colorsOf(latest), picture: artOf(d, latest), cards: cardCounts(latest), variants: [...variantTips(d.id).values()].map((v) => ({ id: v.id, number: v.number, name: v.variant!, ...variantGaps(v) })) };
    });
    return c.json(decks);
  });

  app.post('/api/decks', async (c) => {
    const body = await readJson(c);
    if (typeof body.name !== 'string' || !body.name.trim()) throw bad('Deck name is required.');
    const format = body.format ?? 'standard';
    if (!FORMATS[format]) throw bad(`Unknown format "${format}".`);
    checkDeckName(body.name, format);
    const { lists, source } = listsFromBody(body);
    if (!lists.main.length) throw bad('No cards found in that list.');
    const deck: Deck = { id: store.newId(), name: body.name.trim(), format, kind: body.kind === 'gauntlet' ? 'gauntlet' : 'ours', ...(typeof body.focus === 'boolean' ? { focus: body.focus } : {}), fieldShare: typeof body.fieldShare === 'number' ? body.fieldShare : undefined, createdAt: now() };
    const v = store.transaction(() => { checkDeckName(deck.name, format); store.put('decks', deck); return addVersion(deck, lists, body.notes ?? '', source, body.createdBy ?? c.get('player')?.name); });
    return c.json({ deck, version: versionView(v, deck) }, 201);
  });

  /** Pin history, oldest first, optionally for one format. */
  app.get('/api/pins', (c) => {
    const format = c.req.query('format');
    return c.json(store.all<PinChange>('pins').filter((p) => !format || p.format === format).sort((a, b) => a.at.localeCompare(b.at)));
  });

  app.get('/api/decks/:id', (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const versions = versionsOf(deck.id).map((v) => versionView(v, deck));
    const guides = store.all<Guide>('guides').filter((g) => !blankGuide(g) && versions.some((v) => v.id === g.deckVersionId)).map((g) => ({ id: g.id, deckVersionId: g.deckVersionId, frozen: g.frozen, updatedAt: g.updatedAt }));
    // Counted record of each version, from its own side of every complete match.
    const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
    const records: Record<string, { w: number; l: number; d: number }> = {};
    for (const m of store.all<Match>('matches')) {
      if (!m.complete || matchMode(m, sessions) === 'exploration') continue;
      const r = matchResult(m);
      for (const [side, vid] of [['a', m.aVersionId], ['b', m.bVersionId]] as const) {
        if (!vid || !versions.some((v) => v.id === vid)) continue;
        if (side === 'b' && m.bVersionId && store.get<DeckVersion>('versions', m.aVersionId)?.deckId === deck.id) continue; // a mirror counts once
        const rec = (records[vid] ??= { w: 0, l: 0, d: 0 });
        rec[r === 'draw' ? 'd' : r === side ? 'w' : 'l']++;
      }
    }
    // Lists marked final for an event: the newest of each, on the version it froze.
    const latestFinal = new Map<string, Packet>();
    for (const p of store.all<Packet>('packets')) if (versions.some((v) => v.id === p.deckVersionId) && (latestFinal.get(p.lineage)?.release ?? 0) < p.release) latestFinal.set(p.lineage, p);
    const finals = [...latestFinal.values()].map((p) => ({ id: p.id, versionId: p.deckVersionId, event: p.event, eventId: p.eventId, pilot: p.pilot }));
    return c.json({ deck, versions, guides, records, finals, colors: colorsOf(latestOf(deck.id)), picture: artOf(deck, latestOf(deck.id)), cards: cardMap(versions) });
  });

  app.patch('/api/decks/:id', async (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const body = await readJson(c);
    if (body.name !== undefined) {
      if (!String(body.name).trim()) throw bad('Deck name is required.');
      checkDeckName(String(body.name), deck.format ?? 'standard', deck.id);
      deck.name = String(body.name).trim();
    }
    if (body.kind === 'ours' || body.kind === 'gauntlet') deck.kind = body.kind;
    if (typeof body.focus === 'boolean' && body.focus !== isFocus(deck)) {
      const at = now();
      if (!store.all<PinChange>('pins').length) {
        for (const d of store.all<Deck>('decks')) if (isFocus(d) && !d.archived) store.put('pins', { id: store.newId(), deckId: d.id, format: d.format, focus: true, baseline: true, at } satisfies PinChange);
      }
      store.put('pins', { id: store.newId(), deckId: deck.id, format: deck.format, focus: body.focus, by: c.get('player')?.name, at } satisfies PinChange);
    }
    if (typeof body.focus === 'boolean') deck.focus = body.focus;
    if (body.fieldShare === null || typeof body.fieldShare === 'number') deck.fieldShare = body.fieldShare ?? undefined;
    if (typeof body.archived === 'boolean') deck.archived = body.archived;
    if (body.art === null) deck.art = undefined;
    else if (typeof body.art === 'string') {
      const card = cards.get(body.art);
      if (!card?.image) throw bad(`There is no picture for "${body.art}".`);
      deck.art = card.name;
    }
    return c.json(store.put('decks', deck));
  });

  app.post('/api/decks/:id/versions', async (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const body = await readJson(c);
    const { lists, source } = listsFromBody(body);
    if (!lists.main.length) throw bad('No cards found in that list.');
    const variant = typeof body.variant === 'string' ? body.variant.trim() : undefined;
    if (variant && variant.length > 40) throw bad('Keep the variant name under 40 characters.');
    if (variant && ['main', 'current'].includes(variant.toLowerCase())) throw bad('"Current" is the deck\'s own line. Pick another name.');
    if (body.newVariant && variant && latestOf(deck.id, variant)) throw bad(`There is already a variant called "${variant}".`);
    // `base`: the version this edit was made from. When the line has moved on since, the edit would
    // undo the newer list, so it is refused with what changed and a list that keeps both changes.
    // Editors that send no base save as they always did.
    const tip = latestOf(deck.id, variant);
    const base = typeof body.base === 'string' && !body.newVariant ? store.get<DeckVersion>('versions', body.base) : undefined;
    if (base && tip && base.deckId === deck.id && base.id !== tip.id && tip.hash !== deckHash(lists)) {
      return c.json({
        error: `${tip.createdBy && !sameName(tip.createdBy, c.get('player')?.name) ? tip.createdBy : 'Someone'} saved v${tip.number} while you were editing v${base.number}.`,
        conflict: true, latest: { id: tip.id, number: tip.number }, changes: diffDecks(base, tip), merged: exportArena(mergeDecks(base, tip, lists)),
      }, 409);
    }
    const opts = { variant, parentId: typeof body.parentId === 'string' ? body.parentId : undefined };
    const v = store.transaction(() => addVersion(deck, lists, body.notes ?? '', source, body.createdBy ?? c.get('player')?.name, opts));
    return c.json(versionView(v, deck), 201);
  });

  /** Adopt a variant: its list becomes the newest version of the main line. */
  app.post('/api/versions/:id/make-main', (c) => {
    const v = mustGet<DeckVersion>('versions', c.req.param('id'), 'Version');
    if (!v.variant) throw bad('That version is already the current list.');
    const deck = mustGet<Deck>('decks', v.deckId, 'Deck');
    const lists: DeckLists = { main: v.main, side: v.side, ...(v.companion ? { companion: v.companion } : {}) };
    const nv = store.transaction(() => addVersion(deck, lists, `From ${v.variant} v${v.number}.`, 'edit', c.get('player')?.name, { parentId: v.id }));
    return c.json(versionView(nv, deck), 201);
  });

  /**
   * Start a pilot's list for an event: a new variant of the deck, named for the event and pilot,
   * starting from the version picked. It is changed like any variant and marked final when ready.
   */
  app.post('/api/events/:id/lists', async (c) => {
    const e = mustGet<TourEvent>('events', c.req.param('id'), 'Event');
    const pilot = c.get('player')?.name;
    if (!pilot) throw new HttpError(401, 'Sign in to start a list.');
    const b = await readJson(c);
    const from = mustGet<DeckVersion>('versions', b.deckVersionId, 'Version');
    const deck = mustGet<Deck>('decks', from.deckId, 'Deck');
    if (e.format && Object.hasOwn(FORMATS, e.format) && deck.format !== e.format) throw bad(`${e.name} is ${formatLabel(e.format)} and ${deck.name} is a ${formatLabel(deck.format)} deck.`);
    const variant = eventVariant(e.name, pilot);
    const v = store.transaction(() => {
      if (latestOf(deck.id, variant)) throw new HttpError(409, `${deck.name} already has your list for ${e.name}: "${variant}".`);
      const lists: DeckLists = { main: from.main, side: from.side, ...(from.companion ? { companion: from.companion } : {}) };
      const made = addVersion(deck, lists, `For ${e.name}, from ${from.variant ? `${from.variant} ` : ''}v${from.number}.`, 'edit', pilot, { variant, parentId: from.id });
      return store.put('versions', { ...made, eventId: e.id });
    });
    return c.json(versionView(v, deck), 201);
  });

  app.get('/api/versions', (c) => {
    const decks = new Map(store.all<Deck>('decks').map((d) => [d.id, d]));
    return c.json(store.all<DeckVersion>('versions').map((v) => ({ id: v.id, deckId: v.deckId, number: v.number, variant: v.variant, deckName: decks.get(v.deckId)?.name, kind: decks.get(v.deckId)?.kind, focus: decks.has(v.deckId) && isFocus(decks.get(v.deckId)!), format: decks.get(v.deckId)?.format, checksum: v.hash.slice(0, 12), latest: latestOf(v.deckId, v.variant)?.id === v.id })));
  });

  app.get('/api/versions/:id', (c) => {
    const v = mustGet<DeckVersion>('versions', c.req.param('id'), 'Version');
    const deck = mustGet<Deck>('decks', v.deckId, 'Deck');
    return c.json({ deck, version: versionView(v, deck), cards: cardMap([v]) });
  });

  app.get('/api/versions/:id/export', (c) => {
    const v = mustGet<DeckVersion>('versions', c.req.param('id'), 'Version');
    const fmt = c.req.query('format') ?? 'arena';
    return c.text(fmt === 'mtgo' ? exportMtgo(v) : exportArena(v, cards));
  });

  // Phase reads the team's decks as one of its deck feeds (engine/phase client/src/types/feed.ts):
  // the latest list of every active deck in a format. Phase's web server proxies this with the player's cookie or the team password.
  /**
   * Every list the game client offers for a format: each active deck's newest main-line list,
   * then the newest list of each variant, under the exact name the client shows.
   * Phase keys its deck list by name, so a repeated name gets " 2", " 3".
   */
  const feedEntries = (format: string) => {
    const taken = new Map<string, number>();
    return store.all<Deck>('decks').filter((d) => !d.archived && d.format === format).flatMap((d) => [latestOf(d.id), ...variantTips(d.id).values()].flatMap((v) => {
      if (!v?.main.length) return [];
      const base = phaseDeckName(d, v.variant);
      const seen = (taken.get(base) ?? 0) + 1;
      taken.set(base, seen);
      return [{ deck: d, v, name: seen === 1 ? base : `${base} ${seen}` }];
    }));
  };

  app.get('/api/phase/feed', (c) => {
    const format = c.req.query('format') ?? 'standard';
    if (!Object.hasOwn(FORMATS, format)) throw bad(`Unknown format "${format}".`);
    const wubrg = ['W', 'U', 'B', 'R', 'G'];
    let updated = '';
    const decks = feedEntries(format).map(({ v, name }) => {
      if (v.createdAt > updated) updated = v.createdAt;
      const colors = new Set(v.main.flatMap((e) => cards.get(e.name)?.colors ?? []));
      return {
        name,
        description: `v${v.number}`,
        colors: wubrg.filter((x) => colors.has(x)),
        main: v.main.map((e) => ({ count: e.qty, name: e.name })),
        sideboard: v.side.map((e) => ({ count: e.qty, name: e.name })),
        ...(v.companion ? { companion: v.companion } : {}),
        // Not read by the game client: which registration this entry is.
        format, deckId: v.deckId, versionId: v.id, hash: v.hash,
      };
    });
    // Each format is its own feed. Standard keeps the id the game client already subscribes to.
    const id = format === 'standard' ? 'team-decks' : `team-decks-${format}`;
    const name = format === 'standard' ? 'Team Decks' : `Team Decks · ${formatLabel(format)}`;
    return c.json({ id, name, format, version: 1, updated: updated || now(), decks });
  });

  /**
   * The Play sheet: remember what the player picked, then send them to the game client with
   * that list chosen. When a lobby match comes back, ingest files it by the host's pick, but only if each
   * list actually played is the one picked (matched by its hash).
   *
   * Against a teammate the player either hosts (`host: true`: the game is listed in the lobby
   * under a code the workspace picks) or joins a lobby game (`join: <id>`: only the deck is
   * theirs; best-of, table help and how the match counts are the host's).
   */
  app.post('/api/play', async (c) => {
    const b = await readJson(c);
    const v = mustGet<DeckVersion>('versions', b.versionId, 'Version');
    const deck = mustGet<Deck>('decks', v.deckId, 'Deck');
    const opponent = b.opponent === 'bot' || b.opponent === 'goldfish' ? b.opponent : 'teammate';
    // Only formats an admin turned on. Refuse the others rather than open a deck the game client doesn't list.
    if (deck.archived) throw bad(`${deck.name} is archived.`);
    if (!playableInPhase(deck, true, playFormats())) throw bad(`${formatLabel(deck.format)} games are off. An admin can turn them on under Profile.`);
    const entry = feedEntries(deck.format).find((e) => e.v.id === v.id);
    if (!entry) throw bad(`v${v.number} isn't the newest list of ${v.variant ?? deck.name}, so the game client doesn't offer it.`);
    const player = c.get('player')?.name as string | undefined;
    const startUrl = (pick: Omit<Parameters<typeof phaseStartUrl>[2], 'format' | 'versionId'>) =>
      (auth?.gameUrl ? phaseStartUrl(auth.gameUrl, entry.name, { format: deck.format, versionId: v.id, ...pick }) : null);

    if (opponent === 'teammate' && b.join != null) {
      if (!player) throw bad('Sign in with your own profile to join a game.');
      const g = store.transaction(() => {
        const g = mustGet<OpenGame>('openGames', b.join, 'Game');
        const state = lobbyState(g);
        if (sameName(g.host, player)) throw bad("That's your own game.");
        if (state === 'joining' && !sameName(g.joiner, player)) throw bad(`${g.joiner} is already joining ${g.host}'s game.`);
        if (state !== 'waiting' && state !== 'joining') throw bad(`${g.host}'s game ${state === 'started' ? 'has started' : 'is no longer open'}.`);
        if (g.format !== deck.format) throw bad(`${g.host}'s game is ${formatLabel(g.format)}. Pick a ${formatLabel(g.format)} deck.`);
        closeOpenGamesOf(player);
        const claim = { id: store.newId(), player, versionId: v.id, at: now() };
        // Left as it was by the host, the match counts only when neither list has a known card problem.
        const mode = g.modeAuto ? (gapsOf(v, cardGaps).length ? 'practice' : 'counted') : g.mode;
        const joined: OpenGame = { ...g, mode, joiner: player, joinerVersionId: v.id, joinedAt: claim.at, claimId: claim.id, claims: [...(g.claims ?? []), claim].slice(-20) };
        store.put('openGames', joined);
        store.put('playIntents', { id: store.newId(), player, versionId: v.id, mode, ...(g.questionId ? { questionId: g.questionId } : {}), assist: g.assist, openGameId: g.id, createdAt: now() } satisfies PlayIntent);
        return joined;
      });
      return c.json({ url: startUrl({ opponent, match: g.match, assist: g.assist, join: g.code, claim: g.claimId }), deckName: entry.name, recorded: true, game: lobbyEntry(g, player) });
    }

    const match = b.match === 'bo1' ? 'bo1' : 'bo3';
    const assist: AssistMode = ASSIST_MODES.find((a) => a === b.assist) ?? 'practice';
    // A review match never counts, so it can't be filed as counted or under a question.
    const asked = b.mode === 'practice' || b.mode === 'question' ? b.mode : 'counted';
    // `modeAuto`: the host left it as it was. Outside Standard that means counted if the lists are clean (the joiner's is checked at join).
    const auto = b.modeAuto === true && deck.format !== 'standard' && asked !== 'question' && assist !== 'review' && !gapsOf(v, cardGaps).length;
    const mode = assist === 'review' ? 'practice' : auto ? 'counted' : asked;
    const read = PLAY_READS.find((r) => r === b.read);
    const style = PLAY_STYLES.find((s) => s === b.style);
    // Closed lists mean "one of the team's decks", which only Standard has.
    const lists = b.lists === 'closed' && deck.format === 'standard' ? 'closed' : 'open';
    // The bot's deck: any list the game client offers in this format. Unset plays a random one.
    let bot: string | undefined;
    let botVersion: string | undefined;
    if (opponent === 'bot' && b.botVersionId) {
      const pick = feedEntries(deck.format).find((e) => e.v.id === b.botVersionId);
      if (!pick) throw bad("The game client doesn't offer that bot deck.");
      bot = pick.name;
      botVersion = pick.v.id;
    }
    const q = mode === 'question' ? mustGet<Question>('questions', b.questionId, 'Question') : undefined;
    if (q && questionFormat(q) !== deck.format) throw bad(`Question ${q.number} is about ${formatLabel(questionFormat(q))}. Pick a ${formatLabel(questionFormat(q))} deck or another question.`);

    if (opponent === 'teammate' && b.host === true) {
      if (!player) throw bad('Sign in with your own profile to host a game.');
      const g = store.transaction(() => {
        // One open game per player: hosting again replaces the last one, whose page then stops waiting.
        closeOpenGamesOf(player);
        pruneOpenGames();
        const g: OpenGame = {
          id: store.newId(), host: player, versionId: v.id, format: deck.format, match, assist, lists,
          mode, ...(auto ? { modeAuto: true as const } : {}), ...(q ? { questionId: q.id } : {}), code: freshLobbyCode(), status: 'open', createdAt: now(),
        };
        store.put('openGames', g);
        store.put('playIntents', { id: store.newId(), player, versionId: v.id, mode, ...(q ? { questionId: q.id } : {}), assist, openGameId: g.id, createdAt: now() } satisfies PlayIntent);
        return g;
      });
      return c.json({ url: startUrl({ opponent, match, assist, lists, host: { lobbyId: g.id, code: g.code } }), deckName: entry.name, recorded: true, game: lobbyEntry(g, player) });
    }

    // Only a lobby game (host/join above) files a match by its pick: a pick made here isn't tied to
    // any one game, so the match is filed as exploration. Kept as a record of what was picked.
    if (player && opponent === 'teammate') store.put('playIntents', { id: store.newId(), player, versionId: v.id, mode, ...(q ? { questionId: q.id } : {}), assist, createdAt: now() } satisfies PlayIntent);
    return c.json({ url: startUrl({ opponent, match, assist, style, read, lists, bot, botVersion }), deckName: entry.name, ...(bot ? { botDeckName: bot } : {}), recorded: false });
  });

  // ---------- lobby: teammate games waiting for an opponent ----------
  /** The host's game page checks in every 15 s while it waits. A game not heard from for this long isn't listed. */
  const LOBBY_STALE_MS = 45_000;
  /** How long a game the host just opened shows to the host as opening before its page first checks in. */
  const LOBBY_OPENING_MS = 120_000;
  /** A teammate who took the seat holds it this long. A game that hasn't started by then is open again. */
  const LOBBY_CLAIM_MS = 120_000;
  /** Games that ended (started, closed, gone quiet) are kept this long for filing, then dropped. */
  const LOBBY_KEEP_MS = 3 * 24 * 3600_000;
  /**
   * How long an unfiled started game is offered for Rejoin. The game server keeps a seat a day from
   * when the player left (PHASE_RECONNECT_GRACE_SECS) and saved games two days, so two days from
   * the start covers a match played for up to a day before someone left.
   */
  const IN_PROGRESS_MS = 2 * 24 * 3600_000;
  const msOf = (iso?: string) => (iso ? Date.parse(iso) : 0);
  const sameName = (a?: string, b?: string) => !!a && !!b && a.toLowerCase() === b.toLowerCase();

  function lobbyState(g: OpenGame, at = Date.now()): LobbyEntry['state'] {
    if (g.status !== 'open') return g.status;
    if (g.joiner && at - msOf(g.joinedAt) < LOBBY_CLAIM_MS) return 'joining';
    if (g.seenAt) return at - msOf(g.seenAt) < LOBBY_STALE_MS ? 'waiting' : 'gone';
    return at - msOf(g.createdAt) < LOBBY_OPENING_MS ? 'opening' : 'gone';
  }
  function lobbyEntry(g: OpenGame, me?: string): LobbyEntry {
    const v = store.get<DeckVersion>('versions', g.versionId);
    const deck = v && store.get<Deck>('decks', v.deckId);
    const q = g.questionId ? store.get<Question>('questions', g.questionId) : undefined;
    const mine = sameName(g.host, me);
    const state = lobbyState(g);
    return {
      id: g.id, host: g.host, mine, state, match: g.match, assist: g.assist, lists: g.lists, mode: g.mode, ...(g.modeAuto ? { modeAuto: true as const } : {}), format: g.format, createdAt: g.createdAt,
      ...(q ? { question: { id: q.id, number: q.number, title: q.title } } : {}),
      // Under closed lists only the host sees which deck it is.
      ...(deck && v && (g.lists === 'open' || mine) ? { deck: { id: deck.id, name: v.variant ? `${deck.name} · ${v.variant}` : deck.name, colors: colorsOf(v) } } : {}),
      ...(state === 'joining' ? { joiner: g.joiner } : {}),
    };
  }
  function closeOpenGamesOf(player: string) {
    for (const g of store.all<OpenGame>('openGames')) if (g.status === 'open' && sameName(g.host, player)) store.put('openGames', { ...g, status: 'closed' });
  }
  function pruneOpenGames() {
    const cutoff = Date.now() - LOBBY_KEEP_MS;
    for (const g of store.all<OpenGame>('openGames')) if (msOf(g.createdAt) < cutoff) store.delete('openGames', g.id);
  }
  function freshLobbyCode(): string {
    const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789';
    const taken = new Set(store.all<OpenGame>('openGames').map((g) => g.code));
    for (;;) {
      const code = Array.from(randomBytes(6), (x) => abc[x % abc.length]).join('');
      if (!taken.has(code)) return code;
    }
  }
  const inviteUrl = (id: string) => (auth?.publicUrl ? `${auth.publicUrl.replace(/\/+$/, '')}/#/join/${id}` : undefined);

  /** Games waiting for an opponent, oldest first, and the player's own game while it opens or a teammate joins. */
  app.get('/api/lobby', (c) => {
    const me = c.get('player')?.name as string | undefined;
    const games = store.all<OpenGame>('openGames').filter((g) => g.status === 'open').map((g) => lobbyEntry(g, me))
      .filter((e) => e.state === 'waiting' || (e.mine && (e.state === 'opening' || e.state === 'joining')));
    return c.json(games.sort((a, b) => a.createdAt.localeCompare(b.createdAt)));
  });
  /**
   * The player's started teammate games with no result yet, newest first. The game server keeps a
   * seat for a day after its player leaves, so these can be picked up again from the browser they
   * were played in.
   */
  app.get('/api/lobby/in-progress', (c) => {
    const me = c.get('player')?.name as string | undefined;
    if (!me) return c.json([]);
    const cutoff = Date.now() - IN_PROGRESS_MS;
    const games: GameInProgress[] = store.all<OpenGame>('openGames')
      .filter((g) => g.status === 'started' && !g.filedAt && g.joiner && (sameName(g.host, me) || sameName(g.joiner, me)))
      .map((g) => ({ g, startedAt: g.startedAt ?? g.joinedAt ?? g.createdAt }))
      .filter(({ startedAt }) => msOf(startedAt) > cutoff)
      .map(({ g, startedAt }) => ({ id: g.id, code: g.code, opponent: sameName(g.host, me) ? g.joiner! : g.host, match: g.match, mode: g.mode, assist: g.assist, startedAt }));
    return c.json(games.sort((a, b) => b.startedAt.localeCompare(a.startedAt)));
  });
  /** One game, whatever its state, for an invite link. */
  app.get('/api/lobby/:id', (c) => c.json(lobbyEntry(mustGet<OpenGame>('openGames', c.req.param('id'), 'Game'), c.get('player')?.name)));
  /** The host stops waiting from the workspace. Their game page sees it at its next check-in. */
  app.delete('/api/lobby/:id', (c) => {
    const g = mustGet<OpenGame>('openGames', c.req.param('id'), 'Game');
    const admin = isAdmin(c);
    if (!admin && !sameName(g.host, c.get('player')?.name)) throw new HttpError(403, 'Only the host can close a game.');
    // An admin can also close a started game that never filed a result, which takes it off its players' Rejoin strip.
    if (g.status === 'open' || (admin && g.status === 'started' && !g.filedAt)) store.put('openGames', { ...g, status: 'closed' });
    return c.json({ ok: true });
  });
  /** Admins: every lobby game, newest first, to find stale ones to close. */
  app.get('/api/admin/open-games', (c) => {
    adminOnly(c);
    return c.json(store.all<OpenGame>('openGames').sort((a, b) => b.createdAt.localeCompare(a.createdAt))
      .map((g) => ({ id: g.id, host: g.host, joiner: g.joiner ?? null, status: g.status, createdAt: g.createdAt, startedAt: g.startedAt ?? null, filedAt: g.filedAt ?? null })));
  });
  /**
   * The host's game page (game site session): `waiting` every 15 s while it waits, `started` when
   * the game begins, `closed` when the host stops. The answer says whether the game is still
   * open (it isn't once the host opened another) and who took the seat.
   */
  app.post('/api/auth/lobby', async (c) => {
    const p = c.get('player');
    if (!p) return c.json({ error: 'Sign in required.' }, 401);
    const b = await readJson(c);
    if (b.status !== 'waiting' && b.status !== 'started' && b.status !== 'closed') throw bad('status must be waiting, started or closed.');
    const g = mustGet<OpenGame>('openGames', b.id, 'Game');
    if (!sameName(g.host, p.name)) throw new HttpError(403, 'Only the host reports on a game.');
    if (g.status === 'open') {
      if (b.status === 'waiting') g.seenAt = now();
      else g.status = b.status;
      if (b.status === 'started') {
        g.startedAt = now();
        // The host's page says who actually sat down. A claim that lapsed and was taken by
        // someone else may still have been the one that started the game.
        const seated = typeof b.joiner === 'string' ? b.joiner.trim() : '';
        if (seated && !sameName(seated, g.joiner)) {
          const last = (g.claims ?? []).filter((x) => sameName(x.player, seated)).at(-1);
          Object.assign(g, { joiner: last?.player ?? seated, joinerVersionId: last?.versionId, joinedAt: last?.at, claimId: last?.id });
        }
      }
      store.put('openGames', g);
    }
    const state = lobbyState(g);
    const invite = inviteUrl(g.id);
    return c.json({ status: g.status, ...(state === 'joining' ? { joiner: g.joiner } : {}), ...(invite ? { invite } : {}) });
  });

  /** A joiner's game page gives up the seat it was taking (the player went back to another game). */
  app.post('/api/auth/lobby/leave', async (c) => {
    const p = c.get('player');
    if (!p) return c.json({ error: 'Sign in required.' }, 401);
    const b = await readJson(c);
    const g = store.all<OpenGame>('openGames').find((x) => x.code === b.code && x.status === 'open' && sameName(x.joiner, p.name));
    // Only the page holding the current claim gives it up: a late request from an earlier try doesn't.
    if (g && (!g.claimId || b.claim === g.claimId)) {
      // A claim given up doesn't count toward filing.
      const claims = g.claims?.map((x) => (x.id === g.claimId ? { ...x, left: true as const } : x));
      store.put('openGames', { ...g, joiner: undefined, joinerVersionId: undefined, joinedAt: undefined, claimId: undefined, claims });
    }
    return c.json({ ok: true });
  });

  // ---------- sessions and matches ----------
  app.get('/api/sessions', (c) => {
    const matches = store.all<Match>('matches');
    return c.json(store.all<Session>('sessions').sort((a, b) => b.date.localeCompare(a.date) || b.createdAt.localeCompare(a.createdAt)).map((s) => {
      const ms = matches.filter((m) => m.sessionId === s.id);
      // The formats its matches were played in, so the Matches page can list a session under each.
      const formats = [...new Set(ms.map(formatOfMatch).filter((f): f is string => !!f))].sort();
      return { ...s, matchCount: ms.length, completeCount: ms.filter((m) => m.complete).length, formats };
    }));
  });
  /**
   * Whether a session counts toward win rates is for its players (whoever made it, or played or
   * logged a match in it) and admins. With sign-in off, anyone.
   */
  const canSetSessionMode = (c: Context, s: Session): boolean => {
    if (!authRequired() || c.get('legacy') || c.get('service')) return true;
    const p = c.get('player') as { name?: string; admin?: boolean } | undefined;
    if (!p) return false;
    if (p.admin || sameName(s.createdBy, p.name)) return true;
    return store.all<Match>('matches').some((m) => m.sessionId === s.id && [m.createdBy, m.aPlayer, m.bPlayer].some((n) => sameName(n, p.name)));
  };
  app.post('/api/sessions', async (c) => {
    const b = await readJson(c);
    if (!MODES.includes(b.mode)) throw bad('Pick a session mode.');
    const s: Session = { id: store.newId(), title: b.title?.trim() || 'Test session', date: b.date || teamDay(), mode: b.mode, questionId: b.questionId || undefined, notes: b.notes ?? '', createdBy: c.get('player')?.name, createdAt: now() };
    return c.json(store.put('sessions', s), 201);
  });
  app.patch('/api/sessions/:id', async (c) => {
    const s = mustGet<Session>('sessions', c.req.param('id'), 'Session');
    const b = await readJson(c);
    if (b.title !== undefined) s.title = String(b.title);
    if (b.notes !== undefined) s.notes = String(b.notes);
    if (b.questionId !== undefined) s.questionId = b.questionId || undefined;
    if (b.mode !== undefined && b.mode !== s.mode) {
      if (!MODES.includes(b.mode)) throw bad('Unknown mode.');
      if (!canSetSessionMode(c, s)) throw new HttpError(403, "Only the session's players or an admin can change whether it counts.");
      store.put('log', { id: store.newId(), at: now(), what: `Session ${s.id} mode ${s.mode} -> ${b.mode}` });
      s.mode = b.mode;
    }
    if (b.ended === true) s.endedAt = now();
    if (b.ended === false) s.endedAt = undefined;
    return c.json(store.put('sessions', s));
  });

  const deckName = (id?: string) => (id ? store.get<Deck>('decks', id)?.name : undefined);
  const withNames = (m: Match, vs: Map<string, DeckVersion>) => {
    const a = vs.get(m.aVersionId), b = m.bVersionId ? vs.get(m.bVersionId) : undefined;
    return { ...m, aDeckName: a ? `${deckName(a.deckId) ?? '?'}${a.variant ? ` · ${a.variant}` : ''} v${a.number}` : '?', bDeckName: (deckName(opponentDeckId(m, vs)) ?? '?') + (b ? `${b.variant ? ` · ${b.variant}` : ''} v${b.number}` : '') };
  };
  app.get('/api/sessions/:id', (c) => {
    const s = mustGet<Session>('sessions', c.req.param('id'), 'Session');
    const vs = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
    return c.json({ ...s, matches: store.all<Match>('matches').filter((m) => m.sessionId === s.id).map((m) => ({ ...withNames(m, vs), canChange: canChangeMatch(c, m), replayUrl: canWatchReplay(m, c.get('player'), !authRequired() || !!c.get('legacy')) ? replayUrlOf(m) : undefined, canSetReplayAccess: canSetReplayAccess(c, m) })), canSetMode: canSetSessionMode(c, s) });
  });

  /**
   * One of the day sessions the workspace files games into, for one format. Sessions from before
   * sessions carried a format are Standard's.
   */
  const daySession = (format: string, match: (s: Session) => boolean, make: Omit<Session, 'id' | 'createdAt' | 'format'>): Session => {
    const s = store.all<Session>('sessions').find((x) => (x.format ?? 'standard') === format && match(x));
    return s ?? store.put('sessions', { id: store.newId(), ...make, format, createdAt: now() });
  };
  /** Find a deck of this format by name, or register a new gauntlet deck with no list (an archetype). */
  const deckByName = (name: string, format: string): Deck => {
    const want = name.trim().toLowerCase();
    const named = store.all<Deck>('decks').filter((d) => d.format === format && d.name.toLowerCase() === want);
    const hit = named.find((d) => !d.archived) ?? named[0];
    if (hit) return hit;
    return store.put('decks', { id: store.newId(), name: name.trim(), format, kind: 'gauntlet', createdAt: now() });
  };
  /** Ladder results go to one session per day. */
  const ladderSession = (date: string, format: string): Session => daySession(format, (x) => x.mode === 'ladder' && x.date === date && x.title === 'Leagues and ladder', { title: 'Leagues and ladder', date, mode: 'ladder', notes: '' });
  const cleanReasons = (rs: unknown): string[] | undefined => {
    if (rs === undefined || rs === null) return undefined;
    if (!Array.isArray(rs)) throw bad('Loss reasons must be a list.');
    const out = [...new Set(rs.filter((r): r is string => typeof r === 'string').map((r) => r.trim()).filter(Boolean))];
    return out.length ? out : undefined;
  };
  const cleanGames = (gs: unknown, keep: Game[] = []): Game[] => {
    if (!Array.isArray(gs)) throw bad('Games must be a list.');
    return gs.map((g: any, i: number) => ({
      ...(keep[i] ?? {}),
      number: i + 1, aOnPlay: g?.aOnPlay, winner: g?.winner,
      turns: g?.turns ?? keep[i]?.turns,
      lossReason: typeof g?.lossReason === 'string' && g.lossReason.trim() ? g.lossReason.trim() : undefined,
      note: typeof g?.note === 'string' && g.note.trim() ? g.note.trim() : undefined,
    }));
  };
  /**
   * Opponent from `bDeck` (a name), `bDeckId`, or `bVersionId`. A name or deck id sets the archetype only:
   * the exact list stays unknown unless a version is picked, or the one already set belongs to that deck.
   */
  const applyOpponent = (m: Match, b: any) => {
    // Without our deck there is no format to look the opponent up in; checkMatch says what's missing.
    if (!m.format) return;
    let deckId: string | undefined;
    if (typeof b.bDeck === 'string' && b.bDeck.trim()) {
      const current = m.bDeckId ? store.get<Deck>('decks', m.bDeckId) : undefined;
      deckId = current && current.format === m.format && current.name.toLowerCase() === b.bDeck.trim().toLowerCase() ? current.id : deckByName(b.bDeck, m.format).id;
    } else if (typeof b.bDeckId === 'string' && b.bDeckId) deckId = b.bDeckId;
    if (b.bVersionId !== undefined) m.bVersionId = b.bVersionId || undefined;
    if (deckId) {
      m.bDeckId = deckId;
      if (m.bVersionId && store.get<DeckVersion>('versions', m.bVersionId)?.deckId !== deckId) m.bVersionId = undefined;
    }
    if (m.bVersionId) {
      const v = store.get<DeckVersion>('versions', m.bVersionId);
      if (!v) throw bad("Pick the opponent's deck version.");
      m.bDeckId = v.deckId;
    }
  };
  const isOwnVoice = (c: Context, n: VoiceNote): boolean => {
    const p = c.get('player') as { name?: string; admin?: boolean } | undefined;
    return !authRequired() || !!c.get('legacy') || !!p?.admin || sameName(n.createdBy, p?.name);
  };
  const attachVoice = (c: Context, m: Match, ids: unknown) => {
    if (!Array.isArray(ids)) return;
    for (const id of ids) {
      const n = typeof id === 'string' ? store.get<VoiceNote>('voice', id) : undefined;
      if (n && (n.matchId ? n.matchId === m.id : !n.createdBy || isOwnVoice(c, n))) store.put('voice', { ...n, matchId: m.id });
    }
  };

  /** A match can only go into a session of its own format (day sessions hold one format; sessions made by hand hold any). */
  const checkSessionFormat = (sessionId: string, format?: string) => {
    const s = store.get<Session>('sessions', sessionId);
    const sf = s && sessionFormat(s);
    if (s && sf && sf !== format) throw bad(`"${s.title}" is a ${formatLabel(sf)} session and this is a ${formatLabel(format)} match.`);
  };
  /**
   * Check a match before saving. `skipFormat` is only for an older match whose decks disagree,
   * edited without touching its decks or session: it stays unsettled and counts nowhere.
   */
  const checkMatch = (m: Partial<Match>, skipFormat = false) => {
    if (!m.sessionId || !store.get('sessions', m.sessionId)) throw bad('Pick a session.');
    if (!m.aVersionId || !store.get('versions', m.aVersionId)) throw bad('Pick our deck version.');
    if (!m.bDeckId || !store.get('decks', m.bDeckId)) throw bad("Name the opponent's deck.");
    if (m.bVersionId && !store.get('versions', m.bVersionId)) throw bad("Pick the opponent's deck version.");
    // One format per match: both decks belong to the format the match was played in.
    if (!skipFormat) {
      if (!m.format || !Object.hasOwn(FORMATS, m.format)) throw bad('The match needs a format.');
      for (const d of [store.get<Deck>('decks', store.get<DeckVersion>('versions', m.aVersionId)!.deckId), store.get<Deck>('decks', m.bDeckId)]) {
        if (d && d.format !== m.format) throw bad(`${d.name} is a ${formatLabel(d.format)} deck and this is a ${formatLabel(m.format)} match. Both decks must be from the match's format.`);
      }
      checkSessionFormat(m.sessionId, m.format);
    }
    if (!Array.isArray(m.games)) throw bad('Games must be a list.');
    if (m.complete && !m.games.length) throw bad('A finished match needs at least one game.');
    m.games.forEach((g, i) => {
      if (!['a', 'b', 'draw'].includes(g.winner)) throw bad(`Game ${i + 1} needs a winner.`);
      if (typeof g.aOnPlay !== 'boolean') throw bad(`Game ${i + 1}: who was on the play?`);
    });
    if (m.modeOverride !== undefined && m.modeOverride !== null && !MODES.includes(m.modeOverride)) throw bad('Unknown mode override.');
    if (m.winner !== undefined && m.winner !== 'a' && m.winner !== 'b') throw bad('The match winner must be a or b.');
  };
  /**
   * Who may edit, uncount or delete a match: whoever logged it, either player in it, admins,
   * and scripts with the service or admin token. With sign-in off, everyone.
   */
  const canChangeMatch = (c: Context, m: Match): boolean => {
    if (!authRequired() || c.get('legacy') || c.get('service')) return true;
    const p = c.get('player') as { name?: string; admin?: boolean } | undefined;
    if (!p) return false;
    return !!p.admin || [m.createdBy, m.aPlayer, m.bPlayer].some((n) => sameName(n, p.name));
  };
  /** Who decides whether the team may watch a match's replay: its two players and admins. */
  const canSetReplayAccess = (c: Context, m: Match): boolean => {
    if (!authRequired() || c.get('legacy')) return true;
    const p = c.get('player') as { name?: string; admin?: boolean } | undefined;
    return !!p && (!!p.admin || [m.aPlayer, m.bPlayer].some((n) => sameName(n, p.name)));
  };
  const mustChangeMatch = (c: Context, m: Match) => {
    if (!canChangeMatch(c, m)) throw new HttpError(403, 'Only the players in this match, whoever logged it, or an admin can change it.');
  };
  app.get('/api/matches', (c) => {
    const sid = c.req.query('sessionId');
    const all = store.all<Match>('matches');
    return c.json(sid ? all.filter((m) => m.sessionId === sid) : all);
  });
  app.post('/api/matches', async (c) => {
    const b = await readJson(c);
    // Without a session, a ladder result goes to that day's ladder session.
    const ladderDate = !b.sessionId && b.ladder ? (typeof b.date === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(b.date) ? b.date : teamDay()) : undefined;
    const m: Match = {
      id: store.newId(), sessionId: b.sessionId, aVersionId: b.aVersionId, format: formatOfVersion(b.aVersionId), aPlayer: b.aPlayer?.trim() || undefined, bPlayer: b.bPlayer?.trim() || undefined,
      games: cleanGames(b.games ?? []), lossReasons: cleanReasons(b.lossReasons),
      complete: b.complete ?? true, modeOverride: b.modeOverride || undefined, source: 'manual', venue: b.venue || undefined, notes: typeof b.notes === 'string' ? b.notes.trim() : '', tags: b.tags ?? [], createdAt: now(),
      createdBy: c.get('player')?.name,
    };
    const saved = store.transaction(() => {
      if (ladderDate && m.format) m.sessionId = ladderSession(ladderDate, m.format).id;
      applyOpponent(m, b);
      checkMatch(m);
      store.put('matches', m);
      attachVoice(c, m, b.voiceIds);
      return m;
    });
    return c.json(saved, 201);
  });
  app.patch('/api/matches/:id', async (c) => {
    mustChangeMatch(c, mustGet<Match>('matches', c.req.param('id'), 'Match'));
    // The body first, then the match: two edits that overlap must not each write back their own copy.
    const b = await readJson(c);
    const m = mustGet<Match>('matches', c.req.param('id'), 'Match');
    m.format ??= formatOfMatch(m);
    // An older match whose decks disagree has no format. Notes, results and exclusions can still be
    // edited; changing a deck or the session settles it in our deck's format.
    const unsettled = !m.format;
    const settles = ['aVersionId', 'bDeck', 'bDeckId', 'bVersionId', 'sessionId'].some((k) => b[k] !== undefined);
    for (const k of ['aVersionId', 'aPlayer', 'bPlayer', 'complete', 'venue', 'notes', 'tags', 'sessionId'] as const) if (b[k] !== undefined) (m as any)[k] = b[k];
    if (b.lossReasons !== undefined) m.lossReasons = cleanReasons(b.lossReasons);
    if (b.modeOverride !== undefined) m.modeOverride = b.modeOverride || undefined;
    if (b.games !== undefined) m.games = cleanGames(b.games, m.games);
    // A conceded match's winner; null clears it so the games decide again.
    if (b.winner !== undefined) m.winner = b.winner || undefined;
    // A hand-logged match follows our deck into another format (its opponent must move with it).
    // An engine match stays in the format the game was played in.
    const format = formatOfVersion(m.aVersionId);
    if (unsettled && settles) m.format = format;
    else if (format && m.format && format !== m.format) {
      if (m.source === 'engine') throw bad(`This match was played in ${formatLabel(m.format)}. Pick one of our ${formatLabel(m.format)} decks.`);
      m.format = format;
    }
    const saved = store.transaction(() => {
      applyOpponent(m, b);
      checkMatch(m, unsettled && !settles);
      store.put('matches', m);
      attachVoice(c, m, b.voiceIds);
      return m;
    });
    return c.json(saved);
  });
  app.delete('/api/matches/:id', (c) => {
    const m = mustGet<Match>('matches', c.req.param('id'), 'Match');
    mustChangeMatch(c, m);
    store.put('log', { id: store.newId(), at: now(), what: `Deleted match ${m.id}`, match: m });
    store.delete('matches', m.id);
    for (const n of store.all<VoiceNote>('voice')) if (n.matchId === m.id) deleteVoice(n);
    return c.json({ ok: true });
  });

  // ---------- voice notes ----------
  const audioExt = (mime: string) => (mime.includes('mp4') || mime.includes('m4a') ? 'm4a' : mime.includes('ogg') ? 'ogg' : mime.includes('wav') ? 'wav' : mime.includes('mpeg') ? 'mp3' : 'webm');
  const audioPath = (n: VoiceNote) => path.join(voiceDir!, `${n.id}.${audioExt(n.mime)}`);
  function deleteVoice(n: VoiceNote) {
    store.delete('voice', n.id);
    if (voiceDir) rmSync(audioPath(n), { force: true });
  }
  /** Read a request body, refusing it once it passes `max` bytes. */
  const readLimited = async (req: Request, max: number, tooLong = 'That recording is too long.'): Promise<Buffer> => {
    if (!req.body) return Buffer.alloc(0);
    const parts: Uint8Array[] = [];
    let size = 0;
    const reader = req.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.length;
      if (size > max) { await reader.cancel(); throw new HttpError(413, tooLong); }
      parts.push(value);
    }
    return Buffer.concat(parts);
  };
  /**
   * A recording belongs to its match: the same people may add, move or delete it. One not saved
   * with a match yet belongs to whoever recorded it.
   */
  const mustChangeVoice = (c: Context, n: VoiceNote) => {
    const m = n.matchId ? store.get<Match>('matches', n.matchId) : undefined;
    if (m) mustChangeMatch(c, m);
    else if (n.createdBy && !isOwnVoice(c, n)) throw new HttpError(403, 'Only the person who recorded this or an admin can change it.');
  };
  app.post('/api/voice', async (c) => {
    if (!voiceDir) throw new HttpError(503, 'Voice notes are not set up on this server.');
    const mime = (c.req.header('content-type') ?? '').split(';')[0].trim();
    if (!mime.startsWith('audio/')) throw bad('Send the recording as audio.');
    if (Number(c.req.header('content-length') ?? 0) > MAX_AUDIO) throw new HttpError(413, 'That recording is too long.');
    const buf = await readLimited(c.req.raw, MAX_AUDIO);
    if (!buf.length) throw bad('The recording is empty.');
    const game = Number(c.req.query('game') ?? 0);
    const matchId = c.req.query('matchId') || undefined;
    if (matchId) mustChangeMatch(c, mustGet<Match>('matches', matchId, 'Match'));
    const n: VoiceNote = { id: store.newId(), matchId, game: Number.isInteger(game) && game >= 0 ? game : 0, mime, bytes: buf.length, createdBy: c.get('player')?.name, createdAt: now() };
    writeFileAtomic(audioPath(n), buf);
    return c.json(store.put('voice', n), 201);
  });
  app.get('/api/voice', (c) => {
    const mid = c.req.query('matchId');
    if (!mid) throw bad('matchId is required.');
    return c.json(store.all<VoiceNote>('voice').filter((n) => n.matchId === mid));
  });
  app.get('/api/voice/:id/audio', (c) => {
    const n = mustGet<VoiceNote>('voice', c.req.param('id'), 'Voice note');
    if (!voiceDir) throw notFound('Recording');
    let buf: Buffer;
    try { buf = readFileSync(audioPath(n)); } catch { throw notFound('Recording'); }
    return c.body(new Uint8Array(buf), 200, { 'content-type': n.mime, 'cache-control': 'private, max-age=86400' });
  });
  app.patch('/api/voice/:id', async (c) => {
    const b = await readJson(c);
    const n = mustGet<VoiceNote>('voice', c.req.param('id'), 'Voice note');
    mustChangeVoice(c, n);
    if (Number.isInteger(b.game) && b.game >= 0) n.game = b.game;
    return c.json(store.put('voice', n));
  });
  app.delete('/api/voice/:id', (c) => {
    const n = mustGet<VoiceNote>('voice', c.req.param('id'), 'Voice note');
    mustChangeVoice(c, n);
    deleteVoice(n);
    return c.json({ ok: true });
  });
  // ---------- notes: by matchup and by card ----------
  const resultFor = (m: Match) => {
    const a = m.games.filter((g) => g.winner === 'a').length, bw = m.games.filter((g) => g.winner === 'b').length;
    const r = matchResult(m);
    return { score: `${a}-${bw}`, result: r === 'a' ? 'W' : r === 'b' ? 'L' : 'D' };
  };
  /** Everything written or said about matches between two decks, newest first. */
  app.get('/api/notes/matchup', (c) => {
    const deck = c.req.query('deck'), opp = c.req.query('opp');
    if (!deck || !opp) throw bad('deck and opp are required.');
    const vs = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
    const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
    const voice = store.all<VoiceNote>('voice');
    const out = store.all<Match>('matches')
      .filter((m) => vs.get(m.aVersionId)?.deckId === deck && opponentDeckId(m, vs) === opp)
      .map((m) => ({ ...withNames(m, vs), ...resultFor(m), date: sessions.get(m.sessionId)?.date ?? m.createdAt.slice(0, 10), mode: matchMode(m, sessions), voice: voice.filter((n) => n.matchId === m.id) }))
      .filter((m) => m.notes || m.lossReasons?.length || m.games.some((g) => g.note) || m.voice.length)
      .sort((x, y) => y.date.localeCompare(x.date) || y.createdAt.localeCompare(x.createdAt));
    return c.json(out);
  });
  /** For each card in the deck's newest list, the notes that mention it. */
  app.get('/api/decks/:id/card-notes', (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const latest = latestOf(deck.id);
    if (!latest) return c.json([]);
    const vs = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
    const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
    const qty = new Map<string, { main: number; side: number }>();
    for (const e of latest.main) qty.set(e.name, { main: e.qty, side: qty.get(e.name)?.side ?? 0 });
    for (const e of latest.side) qty.set(e.name, { main: qty.get(e.name)?.main ?? 0, side: e.qty });
    const matchers = cardMatchers([...qty.keys()]);
    const notes = new Map<string, { matchId: string; date: string; opponent: string; result: string; game: number; text: string }[]>();
    for (const m of store.all<Match>('matches')) {
      if (vs.get(m.aVersionId)?.deckId !== deck.id) continue;
      const base = { matchId: m.id, date: sessions.get(m.sessionId)?.date ?? m.createdAt.slice(0, 10), opponent: deckName(opponentDeckId(m, vs)) ?? '?', result: resultFor(m).score };
      const texts: [number, string][] = [[0, m.notes], ...m.games.map((g): [number, string] => [g.number, g.note ?? ''])];
      for (const [game, text] of texts) {
        if (!text?.trim()) continue;
        for (const [card, lines] of findMentions(text, matchers)) for (const line of lines) {
          const l = notes.get(card) ?? [];
          l.push({ ...base, game, text: line });
          notes.set(card, l);
        }
      }
    }
    return c.json([...qty.entries()].map(([name, q]) => ({ name, ...q, notes: (notes.get(name) ?? []).sort((a, b) => b.date.localeCompare(a.date)) }))
      .filter((x) => x.notes.length).sort((a, b) => b.notes.length - a.notes.length || a.name.localeCompare(b.name)));
  });

  /** The match log as a spreadsheet, in the columns the team used before. */
  app.get('/api/export/matches.csv', (c) => {
    const vs = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
    const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
    const cell = (x: unknown) => {
      let t = String(x ?? '');
      // A leading = + - @ would run as a formula in a spreadsheet.
      if (/^[=+\-@\t\r]/.test(t)) t = `'${t}`;
      return /[",\n\r]/.test(t) ? `"${t.replace(/"/g, '""')}"` : t;
    };
    const rows = [['Date', 'Format', 'Deck', 'Version', 'Pilot', 'Opponent', 'Matchup', 'Play/Draw', 'Result', 'Result detail', 'Loss reasons', 'Takeaways', 'Game notes', 'Session', 'Venue']];
    const ms = allMatches().map((m) => ({ m, date: sessions.get(m.sessionId)?.date ?? m.createdAt.slice(0, 10) })).sort((x, y) => x.date.localeCompare(y.date) || x.m.createdAt.localeCompare(y.m.createdAt));
    for (const { m, date } of ms) {
      const a = vs.get(m.aVersionId);
      const deck = a ? store.get<Deck>('decks', a.deckId) : undefined;
      const r = resultFor(m);
      const reasons = [...(m.lossReasons ?? []), ...m.games.flatMap((g) => (g.lossReason ? [g.lossReason] : []))];
      rows.push([date, m.format ?? '', deck?.name ?? '', a ? `v${a.number}` : '', m.aPlayer ?? '', m.bPlayer ?? '', deckName(opponentDeckId(m, vs)) ?? '',
        m.games[0] ? (m.games[0].aOnPlay ? 'P' : 'D') : '', r.result, r.score, [...new Set(reasons)].join('; '), m.notes,
        m.games.filter((g) => g.note).map((g) => `G${g.number}: ${g.note}`).join('\n'), sessions.get(m.sessionId)?.title ?? '', m.venue ?? '']);
    }
    return c.body(rows.map((r) => r.map(cell).join(',')).join('\r\n') + '\r\n', 200, { 'content-type': 'text/csv; charset=utf-8', 'content-disposition': 'attachment; filename="matches.csv"' });
  });

  // ---------- decision logs (training data) ----------
  // The Phase server records every decision in team games and sends the gzipped log here when
  // the match ends, keyed by the same recordId as the match record. Rows for training come from
  // the engine's exporter (phase-decisions); this keeps the files and pairs them with our notes.
  /**
   * `engine` names the engine whose match record has the same recordId (older logs: phase-rs).
   * `file` is the log's file name in decisionsDir (older logs: `<recordId>.jsonl.gz`).
   */
  /**
   * `player` and `bot` mark a game against the bot, recorded in the player's browser: who played
   * it, and the bot's settings. Those logs have no match record.
   */
  type DecisionLog = { id: string; recordId: string; engine?: string; file?: string; bytes: number; receivedAt: string; player?: string; bot?: string };
  const PHASE_ENGINE = 'phase-rs';
  /**
   * Who is sending a match record or a decision log. Records are filed by the game server and by
   * scripts, never from a signed-in browser: a player could otherwise file a made-up result for a
   * game still being played, which releases the table hands and notes held for it. Phase's own
   * records need the game server's key once it has one apart from the team password
   * (PHASE_SERVER_TOKEN); until then the team password stands in for it.
   */
  const recordSource = (c: Context): 'game-server' | 'script' => {
    if (!authRequired() || c.get('legacy') || c.get('gameServer')) return 'game-server';
    const p = c.get('player');
    if (p?.admin) return 'game-server';
    if (p) throw new HttpError(403, 'Results are filed by the game server, not from a signed-in browser.');
    return auth?.gameServerToken ? 'script' : 'game-server';
  };
  const ENGINE_NAME = /^[A-Za-z0-9_.-]{1,40}$/;
  // Phase record ids are game code, generation and seed joined by dashes; anything else is refused
  // rather than rewritten, so two ids can never share a file.
  const RECORD_ID = /^[A-Za-z0-9_-]{1,200}$/;
  // Two engines can use the same record id, so a log is kept per engine. Phase logs keep the ids
  // and file names they had before logs were told apart; '@' can't appear in either part.
  const sha32 = (s: string) => createHash('sha256').update(s).digest('hex').slice(0, 32);
  const decisionLogId = (engine: string, recordId: string) => sha32(engine === PHASE_ENGINE ? recordId : `${engine}:${recordId}`);
  const decisionFile = (engine: string, recordId: string) => (engine === PHASE_ENGINE ? `${recordId}.jsonl.gz` : `${engine}@${recordId}.jsonl.gz`);
  const engineOfLog = (log: DecisionLog) => log.engine ?? PHASE_ENGINE;
  /** The stored log of this engine's record, if any. */
  const findDecisionLog = (engine: string, recordId: string): DecisionLog | undefined => {
    const log = store.get<DecisionLog>('decisionLogs', decisionLogId(engine, recordId));
    return log && engineOfLog(log) === engine ? log : undefined;
  };
  const decisionLogPath = (log: DecisionLog) => path.join(decisionsDir!, log.file ?? `${log.recordId}.jsonl.gz`);
  // Before logs were kept per engine, every log sat under the bare record id and file name.
  // Another engine's log is moved to its own id and file once, at start, so a Phase log with
  // the same record id can't overwrite it. One that can't be moved stays where it was.
  if (decisionsDir) {
    for (const log of store.all<DecisionLog>('decisionLogs')) {
      const engine = engineOfLog(log);
      if (engine === PHASE_ENGINE || log.id !== sha32(log.recordId)) continue;
      const moved: DecisionLog = { ...log, id: decisionLogId(engine, log.recordId), file: decisionFile(engine, log.recordId) };
      try {
        if (existsSync(decisionLogPath(log))) renameSync(decisionLogPath(log), decisionLogPath(moved));
      } catch (err) {
        console.error(`Could not move the ${engine} decision log ${log.recordId}:`, err);
        continue;
      }
      store.transaction(() => {
        store.delete('decisionLogs', log.id);
        store.put<DecisionLog>('decisionLogs', moved);
      });
    }
  }
  app.post('/api/ingest/decisions', async (c) => {
    const from = recordSource(c);
    if (!decisionsDir) throw new HttpError(503, 'Decision logs are not set up on this server.');
    const recordId = c.req.query('recordId') ?? '';
    if (!RECORD_ID.test(recordId)) throw bad('recordId is required: letters, digits, - and _ only.');
    const engine = c.req.query('engine') ?? PHASE_ENGINE;
    if (!ENGINE_NAME.test(engine)) throw bad('engine must be letters, digits, ., - and _ only.');
    if (engine === PHASE_ENGINE && from !== 'game-server') throw new HttpError(403, 'Phase decision logs come from the game server.');
    if (Number(c.req.header('content-length') ?? 0) > MAX_DECISION_LOG) throw new HttpError(413, 'That log is too large.');
    const buf = await readLimited(c.req.raw, MAX_DECISION_LOG, 'That log is too large.');
    // gzip magic number: the log must arrive compressed.
    if (buf.length < 2 || buf[0] !== 0x1f || buf[1] !== 0x8b) throw bad('Send the log gzipped.');
    const existing = findDecisionLog(engine, recordId);
    const log: DecisionLog = { id: existing?.id ?? decisionLogId(engine, recordId), recordId, engine, file: existing?.file ?? decisionFile(engine, recordId), bytes: buf.length, receivedAt: now() };
    // Temp file, then rename: a restart mid-write never leaves a cut-off log under the real name.
    writeFileAtomic(decisionLogPath(log), buf);
    store.put<DecisionLog>('decisionLogs', log);
    return c.json({ recordId, engine, bytes: buf.length }, existing ? 200 : 201);
  });
  // Games against the bot run in the player's browser, where Phase's engine records them in the
  // same format and sends the log here when the match ends. A bot game is no team match: no match
  // record is filed, and the log is kept with who played it and the bot's settings.
  app.post('/api/auth/bot-games', async (c) => {
    const p = c.get('player');
    if (!p) return c.json({ error: 'Sign in required.' }, 401);
    if (!decisionsDir) throw new HttpError(503, 'Decision logs are not set up on this server.');
    if (Number(c.req.header('content-length') ?? 0) > MAX_DECISION_LOG) throw new HttpError(413, 'That log is too large.');
    const sent = await readLimited(c.req.raw, MAX_DECISION_LOG, 'That log is too large.');
    const gzipped = sent.length >= 2 && sent[0] === 0x1f && sent[1] === 0x8b;
    let ends: { first: string; last: string };
    try {
      ends = await logEnds(sent, gzipped);
    } catch {
      throw bad('The log does not decompress, or is too large.');
    }
    const bot = botGameOf(ends);
    // The log is filed for the player who played it, and only that player may send it.
    if (bot.player !== p.name) throw new HttpError(403, 'That log is another player\'s game.');
    const existing = findDecisionLog(PHASE_ENGINE, bot.recordId);
    if (existing && existing.player !== p.name) throw new HttpError(409, 'Another log has that id.');
    const buf = gzipped ? sent : gzipSync(sent);
    const log: DecisionLog = { id: existing?.id ?? decisionLogId(PHASE_ENGINE, bot.recordId), recordId: bot.recordId, engine: PHASE_ENGINE, file: existing?.file ?? decisionFile(PHASE_ENGINE, bot.recordId), bytes: buf.length, receivedAt: now(), player: p.name, bot: bot.settings };
    writeFileAtomic(decisionLogPath(log), buf);
    store.put<DecisionLog>('decisionLogs', log);
    return c.json({ recordId: log.recordId, bytes: buf.length }, existing ? 200 : 201);
  });
  /**
   * What a bot-game log says about itself: its header must say it was recorded in the browser with
   * one person and one bot, and it must end with the match's result (an `end` line with its id).
   */
  function botGameOf({ first, last }: { first: string; last: string }): { recordId: string; settings: string; player: unknown } {
    const parse = (line: string) => { try { return line ? JSON.parse(line) : undefined; } catch { return undefined; } };
    const start = parse(first);
    const end = parse(last);
    if (start?.t !== 'start' || start.host !== 'browser' || !Array.isArray(start.seats) || start.seats.length !== 2) throw bad('That is not a log of a game against the bot.');
    const deciders = start.seats.map((s: { decider?: unknown }) => s?.decider);
    const botSeat = start.seats.find((s: { decider?: unknown }) => s?.decider === 'bot');
    const humanSeat = deciders.indexOf('human');
    if (!deciders.includes('human') || !botSeat || typeof botSeat.settings !== 'string') throw bad('That is not a log of a game against the bot.');
    if (end?.t !== 'end' || typeof end.recordId !== 'string' || !RECORD_ID.test(end.recordId)) throw bad('Send the log once the match is over.');
    // Kept apart from team matches' ids: a browser names its games itself, so its ids could repeat one.
    const recordId = `bot-${end.recordId}`;
    if (!RECORD_ID.test(recordId)) throw bad('Send the log once the match is over.');
    const player = Array.isArray(end.seats) ? end.seats[humanSeat]?.player : undefined;
    return { recordId, settings: botSeat.settings.slice(0, 80), player };
  }
  // Raw logs hold both hands and every result, so they stay with admins and scripts
  // (blind review serves positions through server/reviews.ts instead).
  const { isAdmin } = mountReviews(app, {
    store, cards, phase, authRequired,
    // Blind review replays logs on the Phase server, so it only sees Phase logs.
    logPath: (recordId) => {
      const log = decisionsDir && RECORD_ID.test(recordId) ? findDecisionLog(PHASE_ENGINE, recordId) : undefined;
      return log && decisionLogPath(log);
    },
  });
  const phaseLogPath = (recordId: string) => {
    const log = decisionsDir && RECORD_ID.test(recordId) ? findDecisionLog(PHASE_ENGINE, recordId) : undefined;
    return log && decisionLogPath(log);
  };
  const replays = mountReplays(app, { store, phase, authRequired, logPath: phaseLogPath, cacheDir: decisionsDir && path.join(decisionsDir, 'replays') });
  /** Where a recorded match's replay opens on the game site, when it has a recording. */
  const replayUrlOf = (m: Match): string | undefined => {
    const recordId = m.engine?.name === PHASE_ENGINE ? m.engine.recordId : undefined;
    if (!recordId || !auth?.gameUrl || !m.complete || !phaseLogPath(recordId)) return undefined;
    return `${auth.gameUrl.replace(/\/$/, '')}/replay/team/${encodeURIComponent(recordId)}`;
  };
  app.put('/api/matches/:id/replay-access', async (c) => {
    const mustSet = (m: Match) => {
      if (!canSetReplayAccess(c, m)) throw new HttpError(403, 'Only the players in this match or an admin can change who may watch its replay.');
    };
    mustSet(mustGet<Match>('matches', c.req.param('id'), 'Match'));
    // The body first, then the match: an edit that lands while the body is read must not be
    // written over with the copy read before it.
    const b = await readJson(c);
    if (!REPLAY_ACCESS.includes(b.access)) throw bad('access is team or players.');
    const m = mustGet<Match>('matches', c.req.param('id'), 'Match');
    mustSet(m);
    const next: Match = { ...m, replayAccess: b.access };
    store.put('matches', next);
    return c.json({ access: next.replayAccess });
  });
  const adminOnly = (c: Parameters<typeof isAdmin>[0]) => { if (!isAdmin(c)) throw new HttpError(403, 'Admins only.'); };
  const reading = mountEvents(app, { store, isAdmin, reader: events });
  const { fileTableHands } = mountHands(app, { store, cards, isAdmin });
  /** Admins remove a test recording: the log file and its row, so it leaves Review's decision picker. */
  app.delete('/api/admin/decisions/:recordId', (c) => {
    adminOnly(c);
    const recordId = c.req.param('recordId');
    const engine = c.req.query('engine') ?? PHASE_ENGINE;
    const log = RECORD_ID.test(recordId) && ENGINE_NAME.test(engine) ? findDecisionLog(engine, recordId) : undefined;
    if (!log) throw notFound('Decision log');
    store.put('log', { id: store.newId(), at: now(), what: `Deleted decision log ${engine}:${recordId}`, decisionLog: log });
    store.delete('decisionLogs', log.id);
    if (decisionsDir) rmSync(decisionLogPath(log), { force: true });
    if (engine === PHASE_ENGINE) replays.forget(recordId);
    return c.json({ ok: true });
  });
  app.get('/api/decisions/:recordId/log', (c) => {
    adminOnly(c);
    const recordId = c.req.param('recordId');
    const engine = c.req.query('engine') ?? PHASE_ENGINE;
    const log = decisionsDir && RECORD_ID.test(recordId) && ENGINE_NAME.test(engine) ? findDecisionLog(engine, recordId) : undefined;
    if (!log) throw notFound('Decision log');
    let buf: Buffer;
    try { buf = readFileSync(decisionLogPath(log)); } catch { throw notFound('Decision log'); }
    return c.body(new Uint8Array(buf), 200, { 'content-type': 'application/gzip', 'content-disposition': `attachment; filename="${recordId}.jsonl.gz"` });
  });
  /**
   * One line per decision log with what the team wrote about that match, so training code can
   * pair decisions with flagged mistakes. Seat 0 in the log is side A of the match.
   */
  app.get('/api/export/decisions.jsonl', (c) => {
    adminOnly(c);
    const vs = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
    const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
    const engineMatches = allMatches().filter((m) => m.engine?.recordId);
    const byRecord = new Map(engineMatches.map((m) => [`${m.engine!.name}:${m.engine!.recordId}`, m]));
    // A log from before logs named their engine: the one match with that recordId, whatever its engine.
    const byId = new Map<string, Match | null>();
    for (const m of engineMatches) byId.set(m.engine!.recordId!, byId.has(m.engine!.recordId!) ? null : m);
    const deckOf = (versionId?: string) => {
      const v = versionId ? vs.get(versionId) : undefined;
      const d = v ? store.get<Deck>('decks', v.deckId) : undefined;
      return v ? { deck: d?.name, version: v.number, versionId: v.id } : undefined;
    };
    const lines = store.all<DecisionLog>('decisionLogs').map((log) => {
      const m = log.engine ? byRecord.get(`${log.engine}:${log.recordId}`) : byRecord.get(`${PHASE_ENGINE}:${log.recordId}`) ?? byId.get(log.recordId) ?? undefined;
      const s = m ? sessions.get(m.sessionId) : undefined;
      const engine = engineOfLog(log);
      return JSON.stringify({
        recordId: log.recordId,
        engine,
        log: `/api/decisions/${encodeURIComponent(log.recordId)}/log${engine === PHASE_ENGINE ? '' : `?engine=${encodeURIComponent(engine)}`}`,
        bytes: log.bytes,
        receivedAt: log.receivedAt,
        // A game against the bot: who played it and the bot's settings (the log's header names the
        // decider of each seat too).
        ...(log.bot ? { bot: { player: log.player, settings: log.bot } } : {}),
        match: m ? {
          id: m.id, format: m.format, date: s?.date ?? m.createdAt.slice(0, 10), session: s?.title, mode: matchMode(m, sessions),
          seats: [{ player: m.aPlayer, ...deckOf(m.aVersionId) }, { player: m.bPlayer, ...deckOf(m.bVersionId) }],
          games: m.games.map((g) => ({ number: g.number, onPlay: g.aOnPlay ? 0 : 1, winner: g.winner === 'a' ? 0 : g.winner === 'b' ? 1 : null, lossReason: g.lossReason, note: g.note })),
          lossReasons: m.lossReasons ?? [], notes: m.notes, tags: m.tags,
        } : null,
      });
    });
    return c.body(lines.join('\n') + (lines.length ? '\n' : ''), 200, { 'content-type': 'application/x-ndjson; charset=utf-8', 'content-disposition': 'attachment; filename="decisions.jsonl"' });
  });

  // ---------- questions ----------
  const sortQuestions = (qs: Question[]) => qs.map((q) => ({ ...q, score: questionScore(q) })).sort((a, b) => {
    const done = (q: Question) => (q.status === 'answered' || q.status === 'dropped' ? 1 : 0);
    if (done(a) !== done(b)) return done(a) - done(b);
    const ra = a.captainRank ?? Infinity, rb = b.captainRank ?? Infinity;
    if (ra !== rb) return ra - rb;
    return b.score - a.score;
  });
  const checkQuestion = (q: Question) => {
    if (!q.title?.trim()) throw bad('Write the question.');
    if (!(q.pChange >= 0 && q.pChange <= 1)) throw bad('Chance of changing the decision must be between 0% and 100%.');
    if (!(q.hours > 0)) throw bad('Hours must be more than zero.');
    if (q.captainRank !== undefined && !q.captainReason?.trim()) throw bad('Moving a question by hand needs a reason.');
    if (q.format !== undefined && !Object.hasOwn(FORMATS, q.format)) throw bad(`Unknown format "${q.format}".`);
    if (q.eventId && !store.get('events', q.eventId)) throw bad('That event is gone. Pick another.');
  };
  app.get('/api/questions', (c) => {
    const sessions = store.all<Session>('sessions');
    const matches = store.all<Match>('matches').filter((m) => m.complete && m.modeOverride !== 'exploration');
    return c.json(sortQuestions(store.all<Question>('questions')).map((q) => {
      const ids = new Set(sessions.filter((s) => s.questionId === q.id).map((s) => s.id));
      return { ...q, matchCount: matches.filter((m) => ids.has(m.sessionId)).length };
    }));
  });
  app.post('/api/questions', async (c) => {
    const b = await readJson(c);
    const n = store.all<Question>('questions').reduce((m, q) => Math.max(m, q.number), 0) + 1;
    const q: Question = { id: store.newId(), number: n, title: b.title ?? '', decision: b.decision ?? '', owner: b.owner ?? '', pChange: Number(b.pChange ?? 0.3), cost: Number(b.cost ?? 3), hours: Number(b.hours ?? 2), status: 'open', ...(b.eventId ? { eventId: b.eventId } : {}), format: b.format ?? 'standard', createdAt: now() };
    checkQuestion(q);
    return c.json(store.put('questions', q), 201);
  });
  app.patch('/api/questions/:id', async (c) => {
    const q = mustGet<Question>('questions', c.req.param('id'), 'Question');
    const b = await readJson(c);
    for (const k of ['title', 'decision', 'owner', 'status', 'answer', 'captainReason', 'format'] as const) if (b[k] !== undefined) (q as any)[k] = b[k];
    for (const k of ['pChange', 'cost', 'hours'] as const) if (b[k] !== undefined) q[k] = Number(b[k]);
    if (b.eventId !== undefined) q.eventId = b.eventId || undefined;
    if (b.captainRank === null) { q.captainRank = undefined; q.captainReason = undefined; }
    else if (b.captainRank !== undefined) q.captainRank = Number(b.captainRank);
    checkQuestion(q);
    return c.json(store.put('questions', q));
  });
  app.delete('/api/questions/:id', (c) => c.json({ ok: store.delete('questions', c.req.param('id')) }));

  // ---------- sideboard guides ----------
  app.get('/api/guides', (c) => c.json(store.all<Guide>('guides').filter((g) => !blankGuide(g)).map(guideView)));
  app.get('/api/guides/:id', (c) => {
    const g = guideView(mustGet<Guide>('guides', c.req.param('id'), 'Guide'));
    const v = store.get<DeckVersion>('versions', g.deckVersionId)!;
    return c.json({ ...g, lists: { main: v.main, side: v.side }, cards: cardMap([v]) });
  });
  app.post('/api/guides', async (c) => {
    const b = await readJson(c);
    const v = mustGet<DeckVersion>('versions', b.deckVersionId, 'Version');
    let branches = b.branches === undefined ? undefined : cleanBranches(b.branches);
    if (b.copyFrom) {
      const src = mustGet<Guide>('guides', b.copyFrom, 'Guide');
      branches = structuredClone(src.branches);
    }
    // A new empty guide stays out of lists until someone adds a swap or a note, so starting one and
    // leaving shows teammates nothing. Starting again picks up that empty guide rather than add another.
    if (!branches) {
      const blank = store.all<Guide>('guides').find((x) => x.deckVersionId === v.id && blankGuide(x));
      if (blank) return c.json(guideView(blank), 200);
    }
    const at = now();
    const g: Guide = { id: store.newId(), deckVersionId: v.id, branches: branches ?? [{ id: store.newId(), opponent: 'unknown', side: 'either', ins: [], outs: [] }], frozen: false, createdAt: at, updatedAt: at };
    return c.json(guideView(store.put('guides', g)), 201);
  });
  /** One kept state per editing spell: a player's saves within this long of their last one join it. */
  const GUIDE_SPELL_MS = 5 * 60_000;
  const GUIDE_HISTORY_MAX = 50;
  const sameBranch = (a: GuideBranch | undefined, b: GuideBranch | undefined) => JSON.stringify(a) === JSON.stringify(b);
  /** Keep the guide's current state before a change, unless the same player is still in the spell of edits that made it. */
  function keepGuideState(g: Guide, by: string | undefined) {
    const spell = !!by && sameName(g.updatedBy, by) && Date.now() - msOf(g.updatedAt) < GUIDE_SPELL_MS;
    if (spell) return;
    store.put('guideHistory', { id: store.newId(), guideId: g.id, branches: structuredClone(g.branches), ...(g.updatedBy ? { by: g.updatedBy } : {}), at: g.updatedAt } satisfies GuideSave);
    const saves = store.all<GuideSave>('guideHistory').filter((s) => s.guideId === g.id).reverse();
    for (const old of saves.slice(GUIDE_HISTORY_MAX)) store.delete('guideHistory', old.id);
  }
  /**
   * Change a guide. `branch` (with `base`, the matchup as the editor last had it, or null for a new one)
   * and `removeBranch` (with `base`) change one matchup and refuse with 409 when someone else has
   * changed that matchup since; `branches` replaces the whole guide.
   */
  app.patch('/api/guides/:id', async (c) => {
    // The body first: nothing may wait between reading the guide and writing it back, or two
    // saves that overlap each write their own copy and one matchup's change is lost.
    const b = await readJson(c);
    const g = mustGet<Guide>('guides', c.req.param('id'), 'Guide');
    const by = c.get('player')?.name as string | undefined;
    if (g.frozen && b.frozen !== false) throw new HttpError(409, 'This guide is frozen. Make a copy to change it.');
    const changed = (current: GuideBranch | undefined) => {
      const who = g.updatedBy && !sameName(g.updatedBy, by) ? g.updatedBy : 'Someone';
      return c.json({ error: `${who} changed this matchup since you opened it.`, conflict: true, branch: current ?? null, guide: guideView(g) }, 409);
    };
    let next: GuideBranch[] | undefined;
    if (b.branch !== undefined) {
      const [branch] = cleanBranches([b.branch]);
      const current = g.branches.find((x) => x.id === branch.id);
      const base = b.base == null ? undefined : cleanBranches([b.base])[0];
      // The same change sent again (its answer was lost) is not a clash.
      if (!sameBranch(current, base) && !sameBranch(current, branch)) return changed(current);
      next = current ? g.branches.map((x) => (x.id === branch.id ? branch : x)) : [...g.branches, branch];
    } else if (b.removeBranch !== undefined) {
      const current = g.branches.find((x) => x.id === b.removeBranch);
      if (current && b.base != null && !sameBranch(current, cleanBranches([b.base])[0])) return changed(current);
      next = g.branches.filter((x) => x.id !== b.removeBranch);
    } else if (b.branches !== undefined) next = cleanBranches(b.branches);
    if (next) {
      keepGuideState(g, by);
      g.branches = next;
      g.updatedBy = by;
    }
    if (b.frozen === true) {
      const view = guideView(g);
      if (!view.compiled?.ok) throw bad('Fix the errors before locking the guide.');
      g.frozen = true;
    }
    if (b.frozen === false) g.frozen = false;
    g.updatedAt = changedAt(g);
    return c.json(guideView(store.put('guides', g)));
  });
  /** Earlier states of a guide, newest first. */
  app.get('/api/guides/:id/history', (c) => {
    const g = mustGet<Guide>('guides', c.req.param('id'), 'Guide');
    return c.json(store.all<GuideSave>('guideHistory').filter((s) => s.guideId === g.id).reverse());
  });
  /** Put an earlier state back. What the guide held before is kept too, so a restore can be undone. */
  app.post('/api/guides/:id/restore', async (c) => {
    const g = mustGet<Guide>('guides', c.req.param('id'), 'Guide');
    const b = await readJson(c);
    const save = mustGet<GuideSave>('guideHistory', b.saveId, 'Saved state');
    if (save.guideId !== g.id) throw bad('That saved state is from another guide.');
    if (g.frozen) throw new HttpError(409, 'This guide is frozen. Make a copy to change it.');
    const by = c.get('player')?.name as string | undefined;
    store.put('guideHistory', { id: store.newId(), guideId: g.id, branches: structuredClone(g.branches), ...(g.updatedBy ? { by: g.updatedBy } : {}), at: g.updatedAt } satisfies GuideSave);
    g.branches = structuredClone(save.branches);
    g.updatedBy = by;
    g.updatedAt = changedAt(g);
    return c.json(guideView(store.put('guides', g)));
  });

  // ---------- event packets ----------
  app.get('/api/packets', (c) => {
    const ps = store.all<Packet>('packets');
    const latestRelease = new Map<string, number>();
    for (const p of ps) latestRelease.set(p.lineage, Math.max(latestRelease.get(p.lineage) ?? 0, p.release));
    return c.json(ps.map((p) => ({ ...p, superseded: p.release < (latestRelease.get(p.lineage) ?? 0) })).sort((a, b) => b.createdAt.localeCompare(a.createdAt)));
  });
  app.get('/api/packets/:id', (c) => {
    const p = mustGet<Packet>('packets', c.req.param('id'), 'Packet');
    const v = mustGet<DeckVersion>('versions', p.deckVersionId, 'Version');
    const deck = mustGet<Deck>('decks', v.deckId, 'Deck');
    const later = store.all<Packet>('packets').some((o) => o.lineage === p.lineage && o.release > p.release);
    const compiled = p.guideSnapshot ? compileGuide(v, p.guideSnapshot, boundsOf(deck)) : null;
    return c.json({ ...p, superseded: later, deck, version: versionView(v, deck), cards: cardMap([v]), compiled });
  });
  app.post('/api/packets', async (c) => {
    const b = await readJson(c);
    const v = mustGet<DeckVersion>('versions', b.deckVersionId, 'Version');
    const deck = mustGet<Deck>('decks', v.deckId, 'Deck');
    if (!b.event?.trim() || !b.pilot?.trim()) throw bad('Event and pilot are required.');
    const legality = checkDeck(v, deck.format, cards).filter((i) => i.level === 'error');
    if (legality.length) throw bad(`The list isn't legal: ${legality[0].message}`);
    let snapshot: Packet['guideSnapshot'];
    if (b.guideId) {
      const g = mustGet<Guide>('guides', b.guideId, 'Guide');
      if (g.deckVersionId !== v.id) throw bad('That sideboard guide is for a different version of the deck.');
      if (!compileGuide(v, g.branches, boundsOf(deck)).ok) throw bad('The sideboard guide has errors. Fix them first.');
      snapshot = structuredClone(g.branches);
    }
    const prev = b.lineage ? store.all<Packet>('packets').filter((p) => p.lineage === b.lineage) : [];
    if (b.lineage && !prev.length) throw notFound('Packet');
    if (b.eventId && !store.get('events', b.eventId)) throw notFound('Event');
    const p: Packet = {
      id: store.newId(), event: b.event.trim(), date: b.date ?? '', pilot: b.pilot.trim(), deckVersionId: v.id, guideId: b.guideId || undefined, guideSnapshot: snapshot,
      hardKeeps: b.hardKeeps ?? '', risks: b.risks ?? '', minorityView: b.minorityView ?? '',
      release: prev.reduce((m, x) => Math.max(m, x.release), 0) + 1, lineage: b.lineage ?? '', checksum: v.hash.slice(0, 12), createdAt: now(),
      ...(b.eventId || prev[0]?.eventId ? { eventId: b.eventId || prev[0]?.eventId } : {}),
    };
    if (!p.lineage) p.lineage = p.id;
    return c.json(store.put('packets', p), 201);
  });

  // ---------- analytics ----------
  /** Grids show one format at a time: Standard unless asked. */
  const formatParam = (f?: string) => {
    if (f === undefined || f === '') return 'standard';
    if (!Object.hasOwn(FORMATS, f)) throw bad(`Unknown format "${f}".`);
    return f;
  };
  /** The Home page: the event ahead, matches per day while testing for it, and the latest results. */
  app.get('/api/home', (c) => c.json(buildHome({
    events: store.all<TourEvent>('events'), matches: allMatches(), sessions: store.all('sessions'), versions: store.all('versions'), decks: store.all('decks'),
    format: formatParam(c.req.query('format')), today: teamDay(),
  })));

  app.get('/api/analytics/matrix', (c) => {
    const modes = (c.req.query('modes') ?? 'controlled').split(',').filter((m): m is SessionMode => MODES.includes(m as SessionMode));
    const format = formatParam(c.req.query('format'));
    const day = (k: 'from' | 'to') => {
      const d = c.req.query(k);
      if (d !== undefined && !/^\d{4}-\d{2}-\d{2}$/.test(d)) throw bad(`${k} must be a date like 2027-01-29.`);
      return d || undefined;
    };
    // Optional: only matches played with this table help (engine games report it).
    const assistQ = c.req.query('assist');
    const assist = assistQ ? assistQ.split(',').filter((a): a is AssistMode => ASSIST_MODES.includes(a as AssistMode)) : undefined;
    const m = buildMatrix(store.all('decks'), store.all('versions'), store.all('sessions'), allMatches(), { format, from: day('from'), to: day('to'), modes, assist, currentOnly: c.req.query('current') !== '0' });
    return c.json(m);
  });

  /**
   * Every registered version of a format with its newest frozen guide, for the simulator
   * (`npm run sim:guides`, then `hillsim run --guides FILE`). hillsim finds a deck's guide by its
   * exact 75 and names opponents by deck name.
   */
  app.get('/api/sim/guides', (c) => {
    const format = formatParam(c.req.query('format'));
    const guides = store.all<Guide>('guides').filter((g) => g.frozen).sort((a, b) => a.updatedAt.localeCompare(b.updatedAt));
    const decks = store.all<Deck>('decks').filter((d) => d.format === format).sort((a, b) => a.createdAt.localeCompare(b.createdAt)).flatMap((d) =>
      versionsOf(d.id).map((v) => {
        const g = guides.filter((x) => x.deckVersionId === v.id).at(-1);
        return {
          deck: d.name, kind: d.kind, version: v.number, ...(v.variant ? { variant: v.variant } : {}), version_id: v.id,
          main: v.main, side: v.side,
          guide: g ? { id: g.id, frozen: true, updated_at: g.updatedAt, branches: g.branches } : null,
        };
      }));
    return c.json({ schema: 1, source: 'workspace', format, exported_at: now(), decks });
  });

  app.get('/api/analytics/sim-matrix', (c) => c.json(buildSimMatrix(store.all('decks'), store.all('versions'), store.all<SimStudy>('simStudies'), c.req.query('pilot'), formatParam(c.req.query('format')))));

  // ---------- format backfill (admins) ----------
  // Dry run: what the backfill would write, what needs review, and whether Standard's grids
  // still match the pooled grids from before formats. POST writes it (run the dry run first).
  app.get('/api/admin/formats', (c) => { adminOnly(c); return c.json({ plan: planFormatBackfill(store), reconciliation: reconcileStandard(store) }); });

  // ---------- formats teammates can play (admins) ----------
  // Standard is always on. Turning another format on lists its decks in the Play sheet and adds
  // its starting decks once (seed/<format>-meta.json); turning it off only hides it from Play.
  app.put('/api/admin/play-formats', async (c) => {
    adminOnly(c);
    const b = await readJson(c);
    const format = String(b.format ?? '');
    if (format === 'standard' || !(PLAYABLE_FORMATS as readonly string[]).includes(format)) throw bad(`${formatLabel(format)} can't be turned on or off.`);
    if (typeof b.on !== 'boolean') throw bad('on must be true or false.');
    const on = new Set(store.get<{ id: string; formats: string[] }>('settings', 'playFormats')?.formats ?? []);
    if (b.on) on.add(format); else on.delete(format);
    store.put('settings', { id: 'playFormats', formats: [...on].sort() });
    const seeded = b.on ? seedFormat?.(format) : undefined;
    return c.json({ playFormats: playFormats(), seeded: seeded ?? null });
  });
  app.post('/api/admin/formats/backfill', (c) => {
    adminOnly(c);
    // Snapshot the database next to itself before writing, as `npm run formats -- --apply` does.
    const pending = planFormatBackfill(store);
    const writes = pending.matches.toWrite.length + pending.studies.toWrite.length + pending.sessions.toWrite.length;
    let snapshot: string | undefined;
    if (writes && store.file !== ':memory:') {
      snapshot = `${store.file}.before-formats-${now().replace(/[:.]/g, '-')}`;
      store.backup(snapshot);
    }
    const plan = applyFormatBackfill(store);
    store.put('log', { id: store.newId(), at: now(), what: `Format backfill: ${plan.matches.toWrite.length} matches, ${plan.studies.toWrite.length} studies, ${plan.sessions.toWrite.length} day sessions${snapshot ? `; snapshot ${path.basename(snapshot)}` : ''}` });
    return c.json({ plan, reconciliation: reconcileStandard(store), snapshot: snapshot && path.basename(snapshot) });
  });

  // ---------- meta shares (MTGGoldfish, else MTGO) ----------
  const lastRefresh = (format: string) => store.all<MetaRefresh>('metaRefreshes').filter((r) => r.format === format).sort((a, b) => b.at.localeCompare(a.at))[0];
  const fetchText = meta?.fetchText ?? (async (url: string) => {
    const res = await fetch(url, { headers: { 'User-Agent': 'Mozilla/5.0 (team workspace meta refresh)' }, signal: AbortSignal.timeout(60_000) });
    if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
    return res.text();
  });
  const videre = new VidereCache(fetchText);
  const metaDay = meta?.today ?? (() => teamDay());
  const refreshing = new Set<string>();
  /** Fetch the format's metagame page and write shares, cleared shares and new archetypes. */
  const refreshMeta = async (format: string, by?: string): Promise<MetaRefresh> => {
    let page: Archetype[] = [];
    let why = 'MTGGoldfish sent a metagame page we could not read';
    try {
      const html = await fetchText(`${GOLDFISH}/metagame/${format}/full`);
      page = parseMetagame(html);
      if (page.length < 5) console.warn(`MTGGoldfish (${format}): ${describePage(html)}`);
    } catch (e: any) { why = `MTGGoldfish could not be read (${e.message})`; }
    if (page.length < 5) return refreshFromMtgo(format, why, by);
    const plan = planRefresh(store.all<Deck>('decks'), format, page, meta?.seedUrls);
    const added: string[] = [], skipped: string[] = [];
    // New archetypes: their featured list, fetched before anything is written.
    const fetched: { a: Archetype; text: string; url: string }[] = [];
    for (const a of plan.adds) {
      try {
        const id = featuredDeckId(await fetchText(`${GOLDFISH}/archetype/${a.slug}`));
        if (!id) { skipped.push(`${a.name}: no featured list`); continue; }
        fetched.push({ a, text: await fetchText(`${GOLDFISH}/deck/download/${id}`), url: `${GOLDFISH}/deck/${id}` });
      } catch (e: any) { skipped.push(`${a.name}: ${e.message}`); }
    }
    const day = teamDay();
    const record = store.transaction(() => {
      // Decks can change while the lists download (a rename, a pin, an archive). Plan again on what is
      // stored now, and write only the share fields onto each deck as it is now.
      const fresh = planRefresh(store.all<Deck>('decks'), format, page, meta?.seedUrls);
      const setShare = (id: string, fields: Pick<Deck, 'fieldShare' | 'metaSlug'>) => {
        const d = store.get<Deck>('decks', id);
        if (d) store.put('decks', { ...d, ...fields });
      };
      for (const u of fresh.updates) setShare(u.deckId, { fieldShare: u.share, metaSlug: u.slug });
      for (const d of fresh.dropped) setShare(d.id, { fieldShare: undefined, metaSlug: d.metaSlug });
      const stillNew = new Set(fresh.adds.map((a) => a.slug));
      for (const { a, text, url } of fetched) {
        if (!stillNew.has(a.slug)) { skipped.push(`${a.name}: matched a deck while the list downloaded`); continue; }
        const { lists, unknown } = listsFromBody({ text });
        if (unknown.length || !lists.main.length) { skipped.push(`${a.name}: unknown cards ${unknown.slice(0, 3).join(', ')}`); continue; }
        try { checkDeckName(a.name, format); } catch (e: any) { skipped.push(`${a.name}: ${e.message}`); continue; }
        const deck: Deck = { id: store.newId(), name: a.name, format, kind: 'gauntlet', focus: false, fieldShare: a.share, metaSlug: a.slug, createdAt: now() };
        store.put('decks', deck);
        addVersion(deck, lists, `Starting list: MTGGoldfish featured list, fetched ${day}. ${url}`, 'mtgo', by);
        added.push(a.name);
      }
      const r: MetaRefresh = { id: store.newId(), format, at: now(), ...(by ? { by } : {}), total: page.reduce((n, a) => n + a.decks, 0), updated: fresh.updates.length, added, dropped: fresh.dropped.map((d) => d.name), skipped, page };
      return store.put('metaRefreshes', r);
    });
    return record;
  };
  /** The same from MTGO's last 30 days, when MTGGoldfish can't be read. No deck loses its share: a missing name is more likely spelled differently than gone. */
  const refreshFromMtgo = async (format: string, why: string, by?: string): Promise<MetaRefresh> => {
    let rows: VidereRow[] = [];
    try { rows = await mtgoShares(videre, format); } catch (e: any) { throw new HttpError(502, `${why}, and MTGO's numbers could not be reached (${e.message}). Nothing changed.`); }
    if (rows.length < 5) throw new HttpError(502, `${why}, and there are no MTGO numbers. Nothing changed.`);
    console.log(`Meta shares (${format}): ${why}. Using MTGO.`);
    const plan = () => planMtgo(store.all<Deck>('decks'), format, rows, store.all<MetaName>('metaNames'));
    const added: string[] = [], skipped: string[] = [];
    const fetched: { row: VidereRow; list: MtgoList }[] = [];
    for (const row of plan().adds) {
      try {
        const list = bestList(await mtgoLists(videre, format, row.archetype, daysBefore(metaDay(), LIST_DAYS)), format);
        if (list) fetched.push({ row, list }); else skipped.push(`${row.archetype}: no list we can read`);
      } catch (e: any) { skipped.push(`${row.archetype}: ${e.message}`); }
    }
    return store.transaction(() => {
      // Decks can change while the lists download: plan again on what is stored now.
      const { shares, adds } = plan();
      for (const [id, fieldShare] of shares) store.put('decks', { ...store.get<Deck>('decks', id)!, fieldShare });
      const stillNew = new Set(adds.map((a) => a.archetype));
      for (const { row, list } of fetched) {
        const name = row.archetype;
        if (!stillNew.has(name)) { skipped.push(`${name}: matched a deck while the list downloaded`); continue; }
        const twin = sameDeckAs(list, store.all<Deck>('decks').filter((d) => d.format === format && !d.archived).map((d) => ({ name: d.name, main: latestOf(d.id)?.main ?? [] })));
        if (twin) { skipped.push(`${name}: nearly the same list as ${twin}; match it on Deck names`); continue; }
        try { checkDeckName(name, format); } catch (e: any) { skipped.push(`${name}: ${e.message}`); continue; }
        const deck: Deck = { id: store.newId(), name, format, kind: 'gauntlet', focus: false, fieldShare: row.share, createdAt: now() };
        store.put('decks', deck);
        addVersion(deck, { main: list.main, side: list.side }, mtgoNote(list), 'mtgo', by);
        added.push(name);
      }
      return store.put('metaRefreshes', { id: store.newId(), format, at: now(), source: 'mtgo', ...(by ? { by } : {}), total: rows.reduce((n, r) => n + r.count, 0), updated: shares.size, added, dropped: [], skipped } satisfies MetaRefresh);
    });
  };
  /** The first of the lists that is legal and all in our card database, with its names spelled our way. */
  const bestList = (lists: MtgoList[], format: string): MtgoList | undefined => {
    for (const l of lists) {
      const r = resolveNames(l, cards);
      const list = { ...l, main: r.main, side: r.side };
      if (!r.unknown.length && !checkDeck(list, format, cards).some((i) => i.level === 'error')) return list;
    }
    return undefined;
  };

  // ---------- a newer list for a meta deck ----------
  /**
   * A recent MTGO list for a meta deck whose own is a week old or more. It goes on the deck's line
   * when nobody has changed that line, and beside it as a variant otherwise.
   */
  const newerList = async (deck: Deck, wantId?: number): Promise<{ list: MtgoList; tip: DeckVersion; variant?: string } | undefined> => {
    const tip = latestOf(deck.id);
    if (deck.kind !== 'gauntlet' || deck.archived || !tip || !(META_FORMATS as readonly string[]).includes(deck.format)) return undefined;
    const day = metaDay();
    const from = teamDay(tip.createdAt);
    if (from > daysBefore(day, NEWER_AFTER_DAYS)) return undefined;
    const byKey = new Map(store.all<MetaName>('metaNames').filter((n) => n.format === deck.format).map((n) => [n.id, n]));
    const live = store.all<Deck>('decks').filter((d) => d.format === deck.format && !d.archived);
    const row = (await mtgoShares(videre, deck.format)).filter((r) => { const m = matchName(r.archetype, 'mtgo', deck.format, live, byKey); return r.id !== null && !!m && 'deckId' in m && m.deckId === deck.id; }).sort((a, b) => b.count - a.count)[0];
    if (!row) return undefined;
    const lists = (await mtgoLists(videre, deck.format, row.archetype, daysBefore(day, LIST_DAYS))).filter((l) => l.date > from && (wantId === undefined || l.id === wantId));
    const list = bestList(lists, deck.format);
    if (!list) return undefined;
    // A list the deck already had isn't offered again.
    const hash = deckHash({ main: list.main, side: list.side });
    if (versionsOf(deck.id).some((v) => v.hash === hash)) return undefined;
    return { list, tip, ...(isFocus(deck) || !untouched(versionsOf(deck.id)) ? { variant: `MTGO ${list.date}` } : {}) };
  };
  app.get('/api/decks/:id/newer', async (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    // The page works without it, so a source that is down offers nothing.
    const n = await newerList(deck).catch(() => undefined);
    if (!n) return c.json({ list: null });
    const { main, side, ...from } = n.list;
    return c.json({ list: { ...from, diff: diffDecks(n.tip, { main, side }), gaps: gapsOf({ main, side }, cardGaps) }, variant: n.variant ?? null });
  });
  app.post('/api/decks/:id/newer', async (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const b = await readJson(c);
    if (!Number.isInteger(b.id)) throw bad('Say which list.');
    const n = await newerList(deck, b.id).catch((e: any) => { throw new HttpError(502, `MTGO's lists could not be reached (${e.message}).`); });
    if (!n) throw new HttpError(409, 'That list is no longer offered. Reload the page.');
    const v = store.transaction(() => addVersion(store.get<Deck>('decks', deck.id)!, { main: n.list.main, side: n.list.side }, mtgoNote(n.list), 'mtgo', c.get('player')?.name, { variant: n.variant }));
    return c.json(versionView(v, deck), 201);
  });

  app.get('/api/meta-refresh', (c) => {
    const format = c.req.query('format') ?? 'standard';
    const last = lastRefresh(format);
    return c.json({ last: last ? { ...last, page: undefined } : null, wait: manualWait(last), source: (META_FORMATS as readonly string[]).includes(format) ? (last?.source === 'mtgo' ? 'MTGO' : 'MTGGoldfish') : null });
  });
  app.post('/api/admin/meta-refresh', async (c) => {
    adminOnly(c);
    const body = await readJson(c);
    const format = typeof body.format === 'string' ? body.format : 'standard';
    if (!(META_FORMATS as readonly string[]).includes(format)) throw bad(`No metagame page for ${format}.`);
    const weekly = body.weekly === true && !c.get('player');
    const last = lastRefresh(format);
    if (weekly ? !weeklyDue(last) : manualWait(last) > 0) throw new HttpError(429, 'Shares were updated in the last day. Try again tomorrow.');
    if (refreshing.has(format)) throw new HttpError(409, 'An update is already running.');
    refreshing.add(format);
    try { return c.json({ ...(await refreshMeta(format, c.get('player')?.name)), page: undefined }); }
    finally { refreshing.delete(format); }
  });

  mountMetagame(app, { store, isAdmin, videre, reading, today: meta?.today });

  // ---------- backups (admins) ----------
  // A consistent copy of the whole database, made now (SQLite VACUUM INTO). Decision logs and
  // voice recordings are files next to it and are not included.
  app.get('/api/admin/backup', (c) => {
    adminOnly(c);
    if (store.file === ':memory:') throw new HttpError(404, 'This workspace keeps no database file.');
    const file = path.join(tmpdir(), `workspace-download-${store.newId()}.sqlite`);
    try {
      store.backup(file);
      const buf = readFileSync(file);
      const stamp = now().replace(/[:.]/g, '-');
      return c.body(new Uint8Array(buf), 200, { 'content-type': 'application/vnd.sqlite3', 'content-disposition': `attachment; filename="workspace-${stamp}.sqlite"`, 'cache-control': 'no-store' });
    } finally { rmSync(file, { force: true }); }
  });

  app.get('/api/analytics/outside', (c) => c.json(buildOutsideMatrix(store.all('decks'), store.all<OutsideStudy>('outsideStudies'), c.req.query('id'), formatParam(c.req.query('format')))));

  // Outside matchup data (e.g. MTGDecks). Its own collection; never becomes matches. Re-sending a report replaces it.
  app.post('/api/ingest/outside', async (c) => {
    const rep = (await readJson(c)) as OutsideReport;
    const problems = validateOutsideReport(rep);
    if (problems.length) return c.json({ error: 'Invalid outside report.', problems }, 400);
    const existing = store.get<OutsideStudy>('outsideStudies', rep.id);
    store.put('outsideStudies', { ...rep, receivedAt: existing?.receivedAt ?? now() });
    return c.json({ id: rep.id, created: !existing }, existing ? 200 : 201);
  });

  // ---------- notes from the game table ----------
  // The engine's match key: the record id without the seed ("ABCD-3-9f2c" -> "ABCD-3").
  const matchKey = (recordId: string) => recordId.slice(0, Math.max(0, recordId.lastIndexOf('-')));
  /**
   * The filed Phase match a game table's key belongs to. Only the game server files Phase matches,
   * so a record made up under another engine's name never collects a table's notes or hands.
   */
  const tableMatch = (key: string) => store.all<Match>('matches')
    .find((x) => x.source === 'engine' && x.engine?.name === PHASE_ENGINE && !!x.engine.recordId && matchKey(x.engine.recordId) === key);
  /** Copy the table notes for this match into its games: one line per player, and the loser's reason. */
  function applyGameNotes(m: Match) {
    const rid = m.engine?.recordId;
    if (!rid || m.engine?.name !== PHASE_ENGINE) return;
    const key = matchKey(rid);
    for (const n of store.all<GameNote>('gameNotes')) {
      // A note still tied to a match that was deleted belongs to the match filed in its place.
      const tied = n.matchId && n.matchId !== m.id && store.get<Match>('matches', n.matchId);
      if (n.key !== key || tied) continue;
      const g = m.games.find((x) => x.number === n.game);
      // Only the two players' own notes are filed.
      const side = n.player.toLowerCase() === m.aPlayer?.toLowerCase() ? 'a' : n.player.toLowerCase() === m.bPlayer?.toLowerCase() ? 'b' : undefined;
      if (!g || !side) continue;
      const prefix = `${n.player}: `;
      const lines = (g.note ?? '').split('\n').filter((l) => l.trim() && !l.startsWith(prefix));
      const text = n.note.replace(/\s+/g, ' ').trim();
      if (text) lines.push(prefix + text);
      g.note = lines.join('\n') || undefined;
      // The writer's reason goes on the game once per change of the note. After that the game's
      // reason is the team's to correct, and saving another note doesn't put this one back.
      const moved = n.matchId !== m.id;
      const filed = moved ? undefined : n.reasonFiled ?? n.lossReason;
      const files = !!n.lossReason && filed !== n.lossReason && g.winner !== side && g.winner !== 'draw';
      if (files) g.lossReason = n.lossReason;
      if (moved || files || n.reasonFiled === undefined) store.put('gameNotes', { ...n, matchId: m.id, reasonFiled: files ? n.lossReason : filed ?? '' });
    }
  }
  app.get('/api/auth/game-notes', (c) => {
    const p = c.get('player');
    if (!p) return c.json({ error: 'Sign in required.' }, 401);
    const key = c.req.query('key') ?? '';
    return c.json(store.all<GameNote>('gameNotes').filter((n) => n.key === key && n.player === p.name));
  });
  app.put('/api/auth/game-notes', async (c) => {
    const p = c.get('player');
    if (!p) return c.json({ error: 'Sign in required.' }, 401);
    const b = await readJson(c);
    if (typeof b.key !== 'string' || !/^[A-Za-z0-9_]{1,40}-\d{1,12}$/.test(b.key)) throw bad('key must be the game code and generation, e.g. ABCD-3.');
    if (!Number.isInteger(b.game) || b.game < 1 || b.game > 9) throw bad('game must be a game number.');
    // A field left out keeps what is saved: a table that couldn't read the saved
    // note must not blank it when the player only picks a loss reason.
    const hasNote = b.note !== undefined;
    const hasReason = b.lossReason !== undefined;
    if (!hasNote && !hasReason) throw bad('Send a note or a loss reason.');
    if (hasNote && (typeof b.note !== 'string' || b.note.length > 2000)) throw bad('note must be text, 2000 characters at most.');
    if (hasReason && b.lossReason !== null && b.lossReason !== '' && !(LOSS_REASONS as readonly string[]).includes(b.lossReason)) throw bad('Unknown loss reason.');
    const saved = store.transaction(() => {
      const existing = store.all<GameNote>('gameNotes').find((n) => n.key === b.key && n.game === b.game && n.player === p.name);
      const n: GameNote = {
        id: existing?.id ?? store.newId(), key: b.key, game: b.game, player: p.name,
        note: hasNote ? b.note.trim() : existing?.note ?? '',
        lossReason: hasReason ? b.lossReason || undefined : existing?.lossReason,
        matchId: existing?.matchId, createdAt: existing?.createdAt ?? now(), updatedAt: now(),
      };
      // A reason the player changed is filed again; one left as it was is not (see applyGameNotes).
      const sameReason = !!existing && n.lossReason === existing.lossReason;
      if (sameReason && existing.reasonFiled !== undefined) n.reasonFiled = existing.reasonFiled;
      else if (!sameReason && existing?.matchId) n.reasonFiled = '';
      store.put('gameNotes', n);
      // The match is already in when the note is written after the last game.
      const m = tableMatch(b.key);
      if (m) {
        // A reason the player took back comes off the game, unless someone has since set another.
        const g = m.games.find((x) => x.number === b.game);
        if (g && existing?.lossReason && !n.lossReason && g.lossReason === existing.lossReason) delete g.lossReason;
        applyGameNotes(m);
        store.put('matches', m);
      }
      return { ...n, filed: !!m };
    });
    return c.json(saved);
  });

  // ---------- game table reports (hangs and player reports) ----------
  const MAX_TABLE_REPORTS = 1000;
  const MAX_REPORT_LOG = 40;
  const reportKey = (v: unknown) => {
    if (v == null) return undefined;
    if (typeof v !== 'string' || !/^[A-Za-z0-9_]{1,40}-\d{1,12}$/.test(v)) throw bad('key must be the game code and generation.');
    return v;
  };
  const promptKind = (v: unknown, required: boolean) => {
    if (v == null && !required) return undefined;
    if (typeof v !== 'string' || !/^[A-Za-z]{1,60}$/.test(v)) throw bad('prompt must be the prompt kind.');
    return v;
  };
  app.post('/api/auth/table-reports', async (c) => {
    const p = c.get('player');
    if (!p) return c.json({ error: 'Sign in required.' }, 401);
    const b = await readJson(c);
    const table = b.table === 'phase' || b.table === 'workspace' ? b.table as 'phase' | 'workspace' : 'new' as const;
    let r: TableReport;
    if (b.kind === 'player') {
      if (typeof b.note !== 'string' || !b.note.trim() || b.note.length > 2000) throw bad('note must be text, 2000 characters at most.');
      if (b.turn != null && (!Number.isInteger(b.turn) || b.turn < 0 || b.turn > 10000)) throw bad('turn must be a whole number.');
      if (b.step != null && (typeof b.step !== 'string' || !/^[A-Za-z]{1,40}$/.test(b.step))) throw bad('step must be the step name.');
      if (b.log != null && (!Array.isArray(b.log) || b.log.length > MAX_REPORT_LOG || b.log.some((l: unknown) => typeof l !== 'string' || l.length > 500))) throw bad(`log must be at most ${MAX_REPORT_LOG} lines of text.`);
      if (b.client != null && (typeof b.client !== 'string' || b.client.length > 80)) throw bad('client must be the build, 80 characters at most.');
      if (b.mode != null && (typeof b.mode !== 'string' || !/^[a-z-]{1,20}$/.test(b.mode))) throw bad('mode must be the game mode.');
      if (b.page != null && (typeof b.page !== 'string' || !b.page.startsWith('#/') || b.page.length > 200)) throw bad('page must be the workspace page (#/...), 200 characters at most.');
      r = {
        id: store.newId(), kind: 'player', player: p.name, key: reportKey(b.key), prompt: promptKind(b.prompt, false),
        table, note: b.note.trim(), turn: b.turn ?? undefined, step: b.step ?? undefined, log: b.log ?? [],
        client: b.client ?? undefined, mode: b.mode ?? undefined, page: b.page ?? undefined, createdAt: now(),
      };
    } else {
      if (table === 'workspace') throw bad('Workspace feedback needs a note.');
      const prompt = promptKind(b.prompt, true);
      if (typeof b.waited !== 'number' || !Number.isFinite(b.waited) || b.waited < 0 || b.waited > 86400) throw bad('waited must be seconds.');
      r = { id: store.newId(), kind: 'hang', player: p.name, key: reportKey(b.key), prompt, waited: Math.round(b.waited), table, createdAt: now() };
    }
    store.transaction(() => {
      store.put('tableReports', r);
      const all = store.all<TableReport>('tableReports');
      for (const old of all.slice(0, Math.max(0, all.length - MAX_TABLE_REPORTS))) store.delete('tableReports', old.id);
    });
    return c.json(r, 201);
  });
  /** Newest first, each with where to look at its game: the recorded decisions (blind review) and the match. */
  app.get('/api/table-reports', (c) => {
    adminOnly(c);
    const logs = new Map<string, string>();
    for (const l of store.all<{ recordId: string }>('decisionLogs')) logs.set(matchKey(l.recordId), l.recordId);
    const matches = new Map<string, Match>();
    for (const m of store.all<Match>('matches')) if (m.source === 'engine' && m.engine?.recordId) matches.set(matchKey(m.engine.recordId), m);
    return c.json(store.all<TableReport>('tableReports').reverse().map((r) => {
      const m = r.key ? matches.get(r.key) : undefined;
      return { ...r, kind: r.kind ?? 'hang', recordId: r.key ? logs.get(r.key) : undefined, matchId: m?.id, sessionId: m?.sessionId };
    }));
  });

  // ---------- engine ingest ----------
  app.post('/api/ingest/match', async (c) => {
    const from = recordSource(c);
    const rec = (await readJson(c)) as GameRecord;
    const problems = validateGameRecord(rec);
    if (problems.length) return c.json({ error: 'Invalid game record.', problems }, 400);
    if (rec.engine.name === PHASE_ENGINE && from !== 'game-server') throw new HttpError(403, 'Phase match records come from the game server.');
    needCards();
    const result = store.transaction(() => ingest(rec));
    return c.json(result, result.created ? 201 : 200);
  });

  const r3 = (r: { w: number; l: number; d: number }) => ({ w: r.w, l: r.l, d: r.d });
  const iv = (i: { p: number; lo: number; hi: number }) => ({ p: i.p, lo: i.lo, hi: i.hi });
  // Simulated results go to their own collection and never become matches.
  app.post('/api/ingest/sim', async (c) => {
    const rep = (await readJson(c)) as SimReport;
    const problems = validateSimReport(rep);
    if (problems.length) return c.json({ error: 'Invalid simulation report.', problems }, 400);
    needCards();
    const format = rep.format ?? 'standard';
    const result = store.transaction(() => rep.studies.map((s) => {
      const existing = store.all<SimStudy>('simStudies').find((x) => x.studyId === s.id);
      if (existing && (existing.format ?? 'standard') !== format) throw bad(`Study ${s.id} was sent as ${formatLabel(existing.format ?? 'standard')}, not ${formatLabel(format)}.`);
      const a = versionForSeat({ player: 'sim', deck: s.a.list }, rep.engine.name, format, s.a.name);
      const b = versionForSeat({ player: 'sim', deck: s.b.list }, rep.engine.name, format, s.b.name);
      const control = (side: typeof s.a) => rep.controls?.find((x) => x.hash === side.hash && x.pilot === side.pilot)?.pass;
      const doc: SimStudy = {
        id: existing?.id ?? store.newId(), studyId: s.id, format,
        tool: { name: String(rep.tool?.name ?? 'unknown'), version: String(rep.tool?.version ?? '') },
        engine: { name: rep.engine.name, version: rep.engine.version },
        aVersionId: a.id, bVersionId: b.id, aPilot: s.a.pilot, bPilot: s.b.pilot, unit: s.unit, pairs: s.pairs, baseSeed: s.base_seed,
        games: r3(s.games), winRate: iv(s.win_rate), unresolvedRange: [s.unresolved_range[0], s.unresolved_range[1]], onPlay: r3(s.on_play), onDraw: r3(s.on_draw), game1: r3(s.game1),
        postBoard: s.post_board ? r3(s.post_board) : undefined, matches: s.matches ? r3(s.matches) : undefined,
        matchPoints: s.match_points ?? undefined,
        unresolved: { unfinished: s.unresolved.unfinished, engineErrors: s.unresolved.engine_errors },
        meanTurns: s.mean_turns, label: s.label, caveats: [...(s.caveats ?? [])],
        unverified: { a: s.a.unverified?.length ?? 0, b: s.b.unverified?.length ?? 0 },
        controls: { a: control(s.a), b: control(s.b) }, digest: s.digest, replayCheck: s.replay_check,
        ...(s.unit === 'bo3' ? { board: { mode: boardMode(rep.board), a: s.a.board?.summary, b: s.b.board?.summary, ...(s.a.board?.note ? { aNote: s.a.board.note } : {}), ...(s.b.board?.note ? { bNote: s.b.board.note } : {}) } } : {}),
        // Re-sending an old report doesn't make it the newest study.
        receivedAt: existing?.receivedAt ?? now(),
      };
      store.put('simStudies', doc);
      return { studyId: s.id, id: doc.id, created: !existing };
    }));
    return c.json({ studies: result }, result.some((r) => r.created) ? 201 : 200);
  });

  /**
   * The registered version a seat played, looked up among decks of the match's format only:
   * the same 75 can be registered in two formats, and each format keeps its own results.
   */
  function versionForSeat(seat: GameRecord['seats'][number], engine: string, format: string, nameForNew?: string, filedAs?: string, picked: string[] = []): DeckVersion {
    if (seat.deckVersionId) {
      const v = mustGet<DeckVersion>('versions', seat.deckVersionId, 'Version');
      const vf = formatOfVersion(v.id);
      if (vf !== format) throw bad(`${seat.player}'s deck is a ${formatLabel(vf)} deck and this is a ${formatLabel(format)} match.`);
      return v;
    }
    const parsed = typeof seat.deck === 'string' ? (() => { const p = parseDecklist(seat.deck as string); return resolveNames(p, cards); })() : resolveNames({ main: (seat.deck as DeckLists).main, side: (seat.deck as DeckLists).side ?? [], companion: (seat.deck as DeckLists).companion }, cards);
    const lists: DeckLists = { main: parsed.main, side: parsed.side, companion: parsed.companion };
    const hash = deckHash(lists);
    // A match sent again stays with the version it was filed under while the list is the same,
    // even if another deck with this list was registered since.
    const kept = filedAs ? store.get<DeckVersion>('versions', filedAs) : undefined;
    if (kept && kept.hash === hash && formatOfVersion(kept.id) === format) return kept;
    // The version the player picked to play, when it is this list.
    for (const id of picked) {
      const v = store.get<DeckVersion>('versions', id);
      if (v && v.hash === hash && formatOfVersion(v.id) === format) return v;
    }
    // The newest version with this list: after Make main, games go to the new main version, not the variant it came from.
    const inFormat = new Set(store.all<Deck>('decks').filter((d) => d.format === format).map((d) => d.id));
    const hit = store.all<DeckVersion>('versions').filter((v) => v.hash === hash && inFormat.has(v.deckId)).at(-1);
    if (hit) return hit;
    // Unknown list: register it as a gauntlet deck so nothing is lost. The team can rename or merge it.
    const deck: Deck = { id: store.newId(), name: nameForNew ? `${nameForNew} (${hash.slice(0, 6)})` : `Unregistered list from ${engine} (${hash.slice(0, 6)})`, format, kind: 'gauntlet', createdAt: now() };
    store.put('decks', deck);
    return addVersion(deck, lists, `Created from an ${engine} game record.`, 'engine');
  }

  function engineSession(date: string, format: string): Session {
    const title = `Engine games ${date}`;
    return daySession(format, (x) => x.title === title && x.mode === 'exploration', { title, date, mode: 'exploration', notes: 'Games recorded by the engine without a session. They do not count as data until moved to a controlled session.' });
  }

  /** The day's session for counted team games. */
  function countedSession(date: string, format: string): Session {
    return daySession(format, (x) => x.mode === 'counted' && x.date === date && x.title === 'Team games', { title: 'Team games', date, mode: 'counted', notes: '' });
  }
  /** The day's session for games played toward one question. */
  function questionSession(q: Question, date: string, format: string): Session {
    return daySession(format, (x) => x.questionId === q.id && x.date === date && x.mode === 'controlled', { title: q.title || `Question ${q.number}`, date, mode: 'controlled', questionId: q.id, notes: '' });
  }
  /**
   * The lobby game a match was played in: the same game code (a record id starts with it), opened
   * before the match. The code is the match's identity: the game server keeps a seat for a day
   * after a player leaves, so a match can end long after it began, and it's looked up over all the
   * time lobby games are kept rather than over the Play-pick window.
   */
  function lobbyGameFor(rec: GameRecord): OpenGame | undefined {
    const code = rec.recordId.split('-')[0];
    if (!LOBBY_CODE.test(code)) return undefined;
    const at = Date.parse(rec.startedAt ?? now());
    const since = at - LOBBY_KEEP_MS;
    return store.all<OpenGame>('openGames')
      .filter((g) => g.code === code && msOf(g.createdAt) >= since && msOf(g.createdAt) <= at + 60_000)
      .sort((x, y) => y.createdAt.localeCompare(x.createdAt))[0];
  }
  /**
   * A lobby match is filed by its host's pick. It holds only if the host played the list they
   * hosted with and the joiner the list they joined with (when the joiner came through the lobby).
   */
  function lobbyPick(g: OpenGame | undefined, rec: GameRecord, format: string, played: [DeckVersion, DeckVersion]): { intent: Pick<PlayIntent, 'mode' | 'questionId'>; matches: boolean } | undefined {
    const hostSeat = g ? rec.seats.findIndex((s) => sameName(s.player, g.host)) : -1;
    if (!g || hostSeat < 0) return undefined;
    const joinSeat = 1 - hostSeat;
    const hashOf = (id?: string) => (id ? store.get<DeckVersion>('versions', id)?.hash : undefined);
    let matches = hashOf(g.versionId) === played[hostSeat].hash && formatOfVersion(g.versionId) === format;
    // The joiner must have claimed the seat with the list they played (any of their tries: a second
    // launch doesn't undo the first). Someone who never claimed it doesn't count.
    const joiner = rec.seats[joinSeat]?.player;
    const tried = (g.claims ?? []).filter((x) => sameName(x.player, joiner) && !x.left).map((x) => x.versionId);
    if (!tried.length && g.joinerVersionId && sameName(joiner, g.joiner)) tried.push(g.joinerVersionId);
    matches &&= tried.some((id) => hashOf(id) === played[joinSeat].hash);
    return { intent: { mode: g.mode, questionId: g.questionId }, matches };
  }

  /**
   * Who may watch a filed match's replay, kept when its record is sent again. A record sent
   * again after its match was deleted takes the choice the deleted match had, so "players only"
   * doesn't fall back to the team.
   */
  function replayAccessOf(existing: Match | undefined, engine: string, recordId: string): Pick<Match, 'replayAccess'> {
    const was = existing ?? (engine === PHASE_ENGINE ? deletedPhaseMatchOf(store, recordId) : undefined);
    return was?.replayAccess ? { replayAccess: was.replayAccess } : {};
  }

  function ingest(rec: GameRecord) {
    const existing = store.all<Match>('matches').find((m) => m.engine?.name === rec.engine.name && m.engine?.recordId === rec.recordId);
    // The engine says which format the game was played in. Engines that predate the field only played Standard.
    const was = existing && formatOfMatch(existing);
    if (was && rec.format && rec.format !== was) throw bad(`This match was recorded as ${formatLabel(was)}, not ${formatLabel(rec.format)}.`);
    const format = rec.format ?? was ?? 'standard';
    // Records can arrive late or twice. One that knows less than the match already filed (fewer
    // games, or not finished when the match is) is older and changes nothing.
    if (existing && (rec.games.length < existing.games.length || (existing.complete && !rec.complete))) {
      const s = store.get<Session>('sessions', existing.sessionId);
      return { created: false, matchId: existing.id, sessionId: existing.sessionId, counts: !!s && existing.complete && matchMode(existing, new Map([[s.id, s]])) !== 'exploration', stale: true };
    }
    // A record sent again is the same match. Who played it stays as filed (or as the team corrected
    // it): the names decide who may open and change its replay.
    const players = [existing?.aPlayer || rec.seats[0].player, existing?.bPlayer || rec.seats[1].player];
    // The lobby game this match was played in, if it is that game's first match and its host played.
    const found = lobbyGameFor(rec);
    const lobbyGame = found && (!found.filedRecordId || found.filedRecordId === rec.recordId) && rec.seats.some((s) => sameName(s.player, found.host)) ? found : undefined;
    // The versions each seat picked on the Play sheet: when the same list is registered more than
    // once (a teammate's copy, a variant started from it), the match belongs to the one picked.
    const picked = (seat: number): string[] => {
      if (!lobbyGame) return [];
      const who = rec.seats[seat].player;
      if (sameName(who, lobbyGame.host)) return lobbyGame.versionId ? [lobbyGame.versionId] : [];
      const tried = (lobbyGame.claims ?? []).filter((x) => sameName(x.player, who) && !x.left).map((x) => x.versionId);
      if (!tried.length && lobbyGame.joinerVersionId && sameName(who, lobbyGame.joiner)) tried.push(lobbyGame.joinerVersionId);
      return tried.filter((id): id is string => !!id).reverse();
    };
    const a = versionForSeat(rec.seats[0], rec.engine.name, format, undefined, existing?.aVersionId, picked(0));
    const b = versionForSeat(rec.seats[1], rec.engine.name, format, undefined, existing?.bVersionId, picked(1));
    let sessionId = rec.sessionId;
    if (sessionId && !store.get('sessions', sessionId)) throw bad('Unknown sessionId.');
    if (sessionId) checkSessionFormat(sessionId, format);
    let pickTag: string | undefined;
    // The engine doesn't say when the match began; the lobby game does.
    const startedAt = rec.startedAt ?? lobbyGame?.startedAt ?? now();
    if (!sessionId && !existing) {
      const date = teamDay(startedAt);
      // Only the lobby game a pick was made for decides how a match is filed (Dave, 2026-12-15): a
      // pick doesn't carry over to other games the player starts later.
      const pick = lobbyPick(lobbyGame, rec, format, [a, b]);
      const q = pick?.intent.mode === 'question' && pick.intent.questionId ? store.get<Question>('questions', pick.intent.questionId) : undefined;
      if (pick && !pick.matches) pickTag = 'not-the-picked-list';
      else if (pick?.intent.mode === 'counted') sessionId = countedSession(date, format).id;
      else if (q) sessionId = questionSession(q, date, format).id;
    }
    if (!sessionId) sessionId = existing?.sessionId ?? engineSession(teamDay(startedAt), format).id;
    for (const name of players) {
      if (!store.all<Player>('players').some((p) => p.name.toLowerCase() === name.toLowerCase())) store.put('players', { id: store.newId(), name, createdAt: now() });
    }
    const games = rec.games.map((g, i) => ({ number: g.number ?? i + 1, aOnPlay: g.onPlay === 0, winner: g.winner === null ? 'draw' : g.winner === 0 ? 'a' : 'b', turns: g.turns, seed: g.seed } as Match['games'][number]));
    const downgrade: SessionMode | undefined = rec.usedManualMode || rec.downgradeTo === 'exploration' ? 'exploration' : undefined;
    const m: Match = {
      id: existing?.id ?? store.newId(), sessionId, format, aVersionId: a.id, bVersionId: b.id, aPlayer: players[0], bPlayer: players[1],
      games, winner: rec.matchWinner === undefined ? undefined : rec.matchWinner === 0 ? 'a' : 'b',
      complete: rec.complete, modeOverride: downgrade ?? existing?.modeOverride, source: 'engine',
      ...((rec.assist ?? existing?.assist) ? { assist: rec.assist ?? existing?.assist } : {}),
      ...(replayAccessOf(existing, rec.engine.name, rec.recordId)),
      engine: { name: rec.engine.name, version: rec.engine.version, recordId: rec.recordId, seed: rec.games[0]?.seed },
      notes: existing?.notes ?? '', tags: existing?.tags ?? [...(rec.usedManualMode ? ['manual-mode'] : []), ...(pickTag ? [pickTag] : []), ...(rec.format ? [] : ['format-not-reported'])], createdAt: existing?.createdAt ?? now(),
    };
    // Keep what the team already added: loss tags, notes, the opponent's archetype.
    // Matched by game number: a record may list the games in another order.
    if (existing) {
      m.games.forEach((g) => {
        const was = existing.games.find((x) => x.number === g.number);
        if (was?.lossReason) g.lossReason = was.lossReason;
        if (was?.note) g.note = was.note;
      });
      m.lossReasons = existing.lossReasons;
    }
    // The opponent's side stays as the match has it: the team may have named another archetype
    // (which leaves no version) or pointed it at another version since it was filed.
    const keptDeck = existing?.bDeckId && store.get('decks', existing.bDeckId) && (!existing.bVersionId || store.get('versions', existing.bVersionId));
    if (existing && keptDeck) {
      m.bVersionId = existing.bVersionId;
      m.bDeckId = existing.bDeckId;
    } else m.bDeckId = b.deckId;
    applyGameNotes(m);
    if (lobbyGame) store.put('openGames', { ...lobbyGame, status: lobbyGame.status === 'open' ? 'started' : lobbyGame.status, filedAt: lobbyGame.filedAt ?? now(), filedRecordId: rec.recordId });
    store.put('matches', m);
    fileTableHands(m);
    const s = store.get<Session>('sessions', sessionId)!;
    return { created: !existing, matchId: m.id, sessionId, counts: m.complete && matchMode(m, new Map([[s.id, s]])) !== 'exploration' };
  }

  return app;
}
