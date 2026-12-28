/**
 * Team notes for teammates' own LLMs.
 *
 * Each signed-in player can make a personal notes key on their profile page and give it to their
 * own Claude, ChatGPT or script. The key reads one thing: the team's written notes (match and
 * game notes, loss reasons, mulligan hands and deck mulligan notes, Review answers, session notes
 * and testing questions), seen as the key's owner would see them in the workspace. It can't write,
 * can't reach any other route, and is refused once revoked or once its owner is disabled.
 *
 * Blind questions stay blind: a Review decision or an asked hand appears only after the owner has
 * answered it, skipped to the answer, or is the one who asked it. The feed carries no replays,
 * decision logs or seeds, so the replay "players only" setting and hidden cards are untouched.
 *
 * Two ways in:
 *   GET  /api/notes/feed           JSON (or ?as=md for text to paste into any chat)
 *   POST /api/notes/mcp            an MCP server (Streamable HTTP, JSON responses, no sessions)
 * with the key as `Authorization: Bearer cwn_...`. Never in the URL: paths end up in request logs.
 * The profile page's own download uses the cookie: GET /api/auth/notes/export.
 */
import type { Context, Hono } from 'hono';
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { matchDate, matchMode, matchResult, opponentDeckId } from '../shared/analytics.ts';
import type { Hand } from '../shared/hands.ts';
import { lossReasonLabel, MODE_INFO, questionFormat, type Deck, type DeckVersion, type Match, type Player, type Question, type Session } from '../shared/model.ts';
import { OUTCOMES, phaseLabel, playLabel, reviewTitle, type Answer, type Review, type ReviewAnswer, type ReviewPrompt } from '../shared/review.ts';
import { AuthError, hasLogin } from './auth.ts';
import type { Store } from './store.ts';
import { teamDay } from './day.ts';

/** A personal notes key. The id is the SHA-256 of the key; `ref` names it for revoking. */
export interface NotesKey { id: string; ref: string; playerId: string; label: string; createdAt: string; lastUsedAt?: string }

export const NOTES_KEY_PREFIX = 'cwn_';
/** Keys one player may hold at once. */
export const MAX_NOTES_KEYS = 5;
const LABEL_MAX = 40;
/** Requests one key may make per minute. */
const PER_MINUTE = 120;
/** How many records a section returns unless asked for fewer. */
const DEFAULT_LIMIT = 200;
const MAX_LIMIT = 1000;

const sha = (s: string) => createHash('sha256').update(s).digest('hex');
const now = () => new Date().toISOString();
const fail = (status: number, msg: string) => new AuthError(status, msg);
/** Text from a stored record. Some write paths store whatever was sent, so never trust the type. */
const txt = (v: unknown): string => (typeof v === 'string' ? v : v === undefined || v === null ? '' : String(v));
const list = (v: unknown): string[] => (Array.isArray(v) ? v.map(txt).filter(Boolean) : []);

export const SECTIONS = ['matches', 'hands', 'deckNotes', 'reviews', 'sessions', 'questions'] as const;
export type Section = (typeof SECTIONS)[number];

export interface NotesQuery {
  sections?: Section[];
  /** Only records from this day on (YYYY-MM-DD). */
  since?: string;
  format?: string;
  /** Deck name: our deck or the opponent's, case-insensitive, part of the name is enough. */
  deck?: string;
  /** Player name: either player of a match, the player of a hand. */
  player?: string;
  /** Words to look for in notes, tags and loss reasons. Every word must appear. */
  search?: string;
  limit?: number;
}

/** Read a query from URL parameters or MCP tool arguments. Bad values are refused, not ignored. */
export function parseQuery(raw: Record<string, unknown>): NotesQuery {
  const q: NotesQuery = {};
  const str = (k: string, max = 100) => {
    const v = raw[k];
    if (v === undefined || v === null || v === '') return undefined;
    if (typeof v !== 'string' || v.length > max) throw fail(400, `${k} must be text, ${max} characters at most.`);
    return v.trim() || undefined;
  };
  const sections = raw.sections;
  if (sections !== undefined && sections !== null && sections !== '') {
    const list = Array.isArray(sections) ? sections : String(sections).split(',');
    const bad = list.map((s) => String(s).trim()).filter((s) => !(SECTIONS as readonly string[]).includes(s));
    if (bad.length) throw fail(400, `Unknown section: ${bad.join(', ')}. Use ${SECTIONS.join(', ')}.`);
    q.sections = [...new Set(list.map((s) => String(s).trim()))] as Section[];
  }
  q.since = str('since', 10);
  if (q.since && !/^\d{4}-\d{2}-\d{2}$/.test(q.since)) throw fail(400, 'since must be a date, YYYY-MM-DD.');
  q.format = str('format', 20)?.toLowerCase();
  q.deck = str('deck');
  q.player = str('player', 40);
  q.search = str('search', 200);
  const lim = raw.limit;
  if (lim !== undefined && lim !== null && lim !== '') {
    const n = Number(lim);
    if (!Number.isInteger(n) || n < 1) throw fail(400, 'limit must be a whole number above 0.');
    q.limit = Math.min(n, MAX_LIMIT);
  }
  return q;
}

/** An answer as the feed shows it: a picked play by its label, so it reads and searches like the page. */
const answerView = (prompt: ReviewPrompt, a: Answer) => ({
  ...(a.play ? { play: playLabel(prompt, a.play) } : {}),
  ...(txt(a.line) ? { line: txt(a.line) } : {}),
  ...(txt(a.why) ? { why: txt(a.why) } : {}),
  confidence: a.confidence,
  at: a.at,
});

/** Everything the owner may read, filtered by the query. Newest first in every section. */
export function buildNotes(store: Store, me: Player, q: NotesQuery = {}) {
  const want = new Set<Section>(q.sections?.length ? q.sections : SECTIONS);
  const limit = q.limit ?? DEFAULT_LIMIT;
  const decks = new Map(store.all<Deck>('decks').map((d) => [d.id, d]));
  const versions = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
  const sessions = new Map(store.all<Session>('sessions').map((s) => [s.id, s]));
  const playerName = (id?: string) => (id ? store.get<Player>('players', id)?.name ?? '' : '');
  const lower = (s?: string) => (s ?? '').toLowerCase();
  const words = lower(q.search).split(/\s+/).filter(Boolean);
  const matchesText = (...parts: (string | undefined)[]) => {
    if (!words.length) return true;
    const hay = parts.filter(Boolean).join('\n').toLowerCase();
    return words.every((w) => hay.includes(w));
  };
  const onOrAfter = (day: string) => !q.since || day >= q.since;
  const deckHit = (...names: (string | undefined)[]) => !q.deck || names.some((n) => lower(n).includes(lower(q.deck)));
  const playerHit = (...names: (string | undefined)[]) => !q.player || names.some((n) => lower(n) === lower(q.player));
  const versionName = (id?: string) => {
    const v = id ? versions.get(id) : undefined;
    if (!v) return undefined;
    return `${decks.get(v.deckId)?.name ?? '?'}${v.variant ? ` · ${v.variant}` : ''} v${v.number}`;
  };
  const formatOf = (m: Match) => m.format ?? decks.get(versions.get(m.aVersionId)?.deckId ?? '')?.format;
  const out: Record<string, unknown> = { generatedAt: now(), for: me.name };

  if (want.has('matches')) {
    const rows = store.all<Match>('matches')
      .filter((m) => m.complete)
      .map((m) => {
        const date = txt(matchDate(m, sessions));
        const mode = matchMode(m, sessions);
        const a = m.aPlayer ?? 'Side A', b = m.bPlayer ?? 'Side B';
        const who = (s: 'a' | 'b' | 'draw') => (s === 'draw' ? 'draw' : s === 'a' ? a : b);
        const ourDeck = versionName(m.aVersionId) ?? '?';
        const theirDeck = m.bVersionId ? versionName(m.bVersionId) : decks.get(opponentDeckId(m, versions) ?? '')?.name;
        return {
          id: m.id,
          date,
          format: formatOf(m),
          session: sessions.get(m.sessionId)?.title,
          mode: MODE_INFO[mode]?.label ?? mode,
          counted: (MODE_INFO[mode]?.isData ?? false) && m.assist !== 'review',
          ...(m.venue ? { venue: m.venue } : {}),
          players: { a, b },
          decks: { a: ourDeck, b: theirDeck ?? '?' },
          winner: who(matchResult(m)),
          games: m.games.map((g) => ({
            game: g.number,
            onPlay: g.aOnPlay ? a : b,
            winner: who(g.winner),
            ...(g.turns ? { turns: g.turns } : {}),
            ...(g.lossReason ? { lossReason: lossReasonLabel(txt(g.lossReason)) } : {}),
            ...(g.note ? { note: txt(g.note) } : {}),
          })),
          notes: txt(m.notes) || undefined,
          lossReasons: list(m.lossReasons).length ? list(m.lossReasons).map(lossReasonLabel) : undefined,
          tags: list(m.tags).length ? list(m.tags) : undefined,
        };
      })
      .filter((r) => onOrAfter(r.date) && (!q.format || r.format === q.format) && deckHit(r.decks.a, r.decks.b) && playerHit(r.players.a, r.players.b)
        && matchesText(r.notes, ...(r.tags ?? []), ...(r.lossReasons ?? []), ...r.games.flatMap((g) => [g.note, g.lossReason])))
      .sort((x, y) => y.date.localeCompare(x.date));
    out.matches = rows.slice(0, limit);
  }

  if (want.has('hands')) {
    // An asked hand stays out until its owner answered it, or it is their own.
    const mayRead = (h: Hand) => !h.asked || h.player === me.name || (h.answers ?? []).some((a) => a.player === me.name);
    const rows = store.all<Hand>('hands')
      .filter((h) => mayRead(h) && (h.note || h.tags?.length || h.source === 'game' || h.asked || h.inGuide))
      .map((h) => {
        const deck = decks.get(h.deckId);
        return {
          id: h.id,
          date: teamDay(h.createdAt),
          format: deck?.format,
          deck: versionName(h.versionId) ?? deck?.name ?? '?',
          opponent: h.opponent,
          ...(h.player ? { player: h.player } : {}),
          source: h.source,
          side: h.side,
          game: h.game,
          mulligans: h.mulligans,
          seen: h.seen,
          kept: h.kept,
          ...(h.bottom?.length ? { bottom: h.bottom } : {}),
          ...(h.won !== undefined ? { won: h.won } : {}),
          note: txt(h.note) || undefined,
          tags: list(h.tags).length ? list(h.tags) : undefined,
          ...(h.inGuide ? { inGuide: true } : {}),
          ...(h.asked ? { teamAnswers: (h.answers ?? []).map((a) => ({ player: a.player, kept: a.kept, ...(a.why ? { why: a.why } : {}) })) } : {}),
        };
      })
      .filter((r) => onOrAfter(r.date) && (!q.format || r.format === q.format) && deckHit(r.deck, r.opponent) && playerHit(r.player)
        && matchesText(r.note, ...(r.tags ?? []), ...(r.teamAnswers ?? []).map((a) => a.why)))
      .sort((x, y) => y.date.localeCompare(x.date));
    out.hands = rows.slice(0, limit);
  }

  if (want.has('deckNotes')) {
    const rows = store.all<{ id: string; text: string; by?: string; updatedAt?: string }>('handNotes')
      .filter((n) => txt(n.text).trim())
      .map((n) => {
        const deck = decks.get(n.id);
        return { deck: deck?.name ?? '?', format: deck?.format, mulliganNotes: txt(n.text), by: n.by, updatedAt: n.updatedAt };
      })
      .filter((r) => (!q.since || (r.updatedAt ?? '') >= q.since) && (!q.format || r.format === q.format) && deckHit(r.deck) && matchesText(r.mulliganNotes));
    out.deckNotes = rows.slice(0, limit);
  }

  if (want.has('reviews')) {
    const answers = store.all<ReviewAnswer>('reviewAnswers');
    const rows = store.all<Review>('reviews')
      .flatMap((r) => {
        const mine = answers.find((a) => a.reviewId === r.id && a.playerId === me.id);
        const picked = r.createdBy === me.id;
        // The Review page's reveal boundary, with no admin exception: the feed never spoils a blind answer.
        if (!picked && !mine) return [];
        const seesRest = picked || !!mine?.restAt;
        const b = r.prompt.board;
        return [{
          id: r.id,
          date: teamDay(r.createdAt),
          title: reviewTitle(r.prompt),
          question: r.question,
          position: { game: b.game, turn: b.turn, step: phaseLabel(b.phase), yourTurn: b.your_turn, decision: b.decision, you: b.you, opponent: b.opponent, stack: b.stack },
          history: r.prompt.history,
          played: r.reveal.played,
          ...(r.reveal.play ? { playedChoice: playLabel(r.prompt, r.reveal.play) } : {}),
          ...(seesRest ? { after: r.reveal.continuation, gameResult: r.reveal.game_result, matchResult: r.reveal.match_result } : {}),
          answers: answers.filter((a) => a.reviewId === r.id && a.first).map((a) => ({
            player: playerName(a.playerId), first: answerView(r.prompt, a.first!), ...(a.revisions.length ? { latest: answerView(r.prompt, a.revisions.at(-1)!) } : {}),
          })),
          ...(r.resolution ? { resolution: { outcome: OUTCOMES[r.resolution.outcome], note: r.resolution.note || undefined, owner: r.resolution.owner } } : {}),
        }];
      })
      .filter((r) => onOrAfter(r.date) && playerHit(...r.answers.map((a) => a.player))
        && matchesText(r.question, r.resolution?.note, r.playedChoice, ...r.answers.flatMap((a) => [a.first.play, a.first.line, a.first.why, a.latest?.play, a.latest?.line, a.latest?.why])))
      .sort((x, y) => y.date.localeCompare(x.date));
    out.reviews = rows.slice(0, limit);
  }

  if (want.has('sessions')) {
    const rows = [...sessions.values()]
      .filter((s) => txt(s.notes).trim())
      .map((s) => ({ id: s.id, date: txt(s.date), title: txt(s.title), format: s.format, mode: MODE_INFO[s.mode]?.label ?? s.mode, notes: txt(s.notes) }))
      .filter((r) => onOrAfter(r.date) && (!q.format || !r.format || r.format === q.format) && matchesText(r.title, r.notes))
      .sort((x, y) => y.date.localeCompare(x.date));
    out.sessions = rows.slice(0, limit);
  }

  if (want.has('questions')) {
    const rows = store.all<Question>('questions')
      .map((x) => ({ number: Number(x.number) || 0, title: txt(x.title), decision: txt(x.decision), status: x.status, format: questionFormat(x), ...(x.answer ? { answer: txt(x.answer) } : {}), date: teamDay(x.createdAt) }))
      .filter((r) => (!q.format || r.format === q.format) && matchesText(r.title, r.decision, r.answer))
      .sort((x, y) => y.number - x.number);
    out.questions = rows.slice(0, limit);
  }
  return out;
}

/** The same notes as plain text, to paste into a chat. */
export function notesMarkdown(feed: ReturnType<typeof buildNotes>): string {
  const L: string[] = [`# Team notes (for ${feed.for}, ${String(feed.generatedAt).slice(0, 16).replace('T', ' ')} UTC)`];
  const oneLine = (s?: string) => (s ?? '').replace(/\s*\n\s*/g, ' / ');
  const matches = feed.matches as any[] | undefined;
  if (matches?.length) {
    L.push('', '## Matches');
    for (const m of matches) {
      L.push('', `### ${m.date} · ${m.players.a} (${m.decks.a}) vs ${m.players.b} (${m.decks.b}) · winner ${m.winner}`);
      L.push(`${m.format ?? ''} · ${m.mode}${m.counted ? '' : ' (not counted)'}${m.session ? ` · ${m.session}` : ''}`);
      for (const g of m.games) L.push(`- Game ${g.game}: ${g.onPlay} on the play, ${g.winner === 'draw' ? 'draw' : `${g.winner} won`}${g.turns ? `, ${g.turns} turns` : ''}${g.lossReason ? ` · loss reason: ${g.lossReason}` : ''}${g.note ? ` · ${oneLine(g.note)}` : ''}`);
      if (m.lossReasons) L.push(`Loss reasons: ${m.lossReasons.join(', ')}`);
      if (m.tags) L.push(`Tags: ${m.tags.join(', ')}`);
      if (m.notes) L.push(`Notes: ${m.notes}`);
    }
  }
  const hands = feed.hands as any[] | undefined;
  if (hands?.length) {
    L.push('', '## Opening hands');
    for (const h of hands) {
      L.push('', `### ${h.date} · ${h.deck} vs ${h.opponent} · game ${h.game} on the ${h.side}${h.player ? ` · ${h.player}` : ''}`);
      h.seen.forEach((seven: string[], i: number) => L.push(`- ${i < h.seen.length - 1 ? 'Mulliganed' : h.kept ? 'Kept' : 'Mulliganed'}: ${seven.join(', ')}`));
      if (h.bottom) L.push(`Bottom: ${h.bottom.join(', ')}`);
      if (h.won !== undefined) L.push(`Game ${h.won ? 'won' : 'lost'}`);
      if (h.tags) L.push(`Tags: ${h.tags.join(', ')}`);
      if (h.note) L.push(`Note: ${h.note}`);
      for (const a of h.teamAnswers ?? []) L.push(`- ${a.player} would ${a.kept ? 'keep' : 'mulligan'}${a.why ? `: ${oneLine(a.why)}` : ''}`);
    }
  }
  const deckNotes = feed.deckNotes as any[] | undefined;
  if (deckNotes?.length) {
    L.push('', '## Mulligan notes by deck');
    for (const n of deckNotes) L.push('', `### ${n.deck}`, n.mulliganNotes);
  }
  const reviews = feed.reviews as any[] | undefined;
  if (reviews?.length) {
    L.push('', '## Review decisions');
    for (const r of reviews) {
      L.push('', `### ${r.title}`, `Question: ${r.question}`, `Played: ${r.playedChoice ?? (r.played.map((x: any) => x.text).join(' / ') || '?')}`);
      if (r.after?.length) L.push(`After: ${r.after.map((x: any) => x.text).join(' / ')}`);
      if (r.gameResult) L.push(`Game result for that seat: ${r.gameResult}`);
      for (const a of r.answers) {
        const ans = a.latest ?? a.first;
        const what = [ans.play, ans.line && oneLine(ans.line)].filter(Boolean).join('; ') || '(no play written)';
        L.push(`- ${a.player} (${ans.confidence}): ${what}${ans.why ? ` because ${oneLine(ans.why)}` : ''}`);
      }
      if (r.resolution) L.push(`Outcome: ${r.resolution.outcome}${r.resolution.note ? `: ${r.resolution.note}` : ''}`);
    }
  }
  const sessions = feed.sessions as any[] | undefined;
  if (sessions?.length) {
    L.push('', '## Session notes');
    for (const s of sessions) L.push('', `### ${s.date} · ${s.title}`, s.notes);
  }
  const questions = feed.questions as any[] | undefined;
  if (questions?.length) {
    L.push('', '## Testing questions');
    for (const x of questions) L.push(`- Q${x.number} ${x.title} (${x.status})${x.decision ? `. Decides: ${x.decision}` : ''}${x.answer ? `. Answer: ${oneLine(x.answer)}` : ''}`);
  }
  return L.join('\n') + '\n';
}

// ---------- MCP ----------
const MCP_VERSIONS = ['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05'];
const filterProps = {
  since: { type: 'string', description: 'Only records from this day on, YYYY-MM-DD.' },
  format: { type: 'string', description: 'standard, modern or pioneer.' },
  deck: { type: 'string', description: 'Part of a deck name: ours or the opponent\'s.' },
  player: { type: 'string', description: 'A teammate\'s name.' },
  limit: { type: 'integer', minimum: 1, maximum: MAX_LIMIT, description: `Most records per section (default ${DEFAULT_LIMIT}).` },
};
const TOOLS = [
  {
    name: 'get_team_notes',
    title: 'Get team notes',
    description: 'The team\'s Magic testing notes: match results with game notes and loss reasons, opening hands with keep/mulligan notes, deck mulligan notes, blind Review decisions with teammates\' answers, session notes and testing questions. Newest first. Leave sections out for all of them.',
    inputSchema: {
      type: 'object',
      properties: { sections: { type: 'array', items: { type: 'string', enum: [...SECTIONS] } }, ...filterProps },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'search_team_notes',
    title: 'Search team notes',
    description: 'Find team notes that mention every word of the query (in notes, tags, loss reasons and Review answers).',
    inputSchema: {
      type: 'object',
      properties: { query: { type: 'string', description: 'Words to look for, e.g. "sweeper flood".' }, sections: { type: 'array', items: { type: 'string', enum: [...SECTIONS] } }, ...filterProps },
      required: ['query'],
      additionalProperties: false,
    },
    annotations: { readOnlyHint: true, openWorldHint: false },
  },
];
const INSTRUCTIONS = 'Read-only notes from a Magic: The Gathering team\'s playtesting workspace. Side A of a match is usually the team\'s own deck. "counted" matches are normal games that go into win rates. Review decisions are blind questions: a position, what teammates would do, and what was actually played.';

type Rpc = { jsonrpc?: string; id?: string | number | null; method?: string; params?: any };
const rpcError = (id: Rpc['id'], code: number, message: string) => ({ jsonrpc: '2.0', id: id ?? null, error: { code, message } });

function handleRpc(store: Store, me: Player, msg: Rpc): object | undefined {
  if (!msg || typeof msg !== 'object' || Array.isArray(msg)) return rpcError(null, -32600, 'Invalid request.');
  // A client's reply to a server request (none are ever sent) or a notification: nothing to answer.
  if (msg.method === undefined && ('result' in msg || 'error' in msg)) return undefined;
  if (msg.jsonrpc !== '2.0' || typeof msg.method !== 'string') return rpcError(msg.id, -32600, 'Invalid request.');
  if (msg.id === undefined) return undefined;
  const ok = (result: object) => ({ jsonrpc: '2.0', id: msg.id, result });
  switch (msg.method) {
    case 'initialize': {
      const asked = msg.params?.protocolVersion;
      return ok({
        protocolVersion: MCP_VERSIONS.includes(asked) ? asked : MCP_VERSIONS[0],
        capabilities: { tools: { listChanged: false } },
        serverInfo: { name: 'team-notes', title: 'Team notes', version: '1.0.0' },
        instructions: INSTRUCTIONS,
      });
    }
    case 'ping': return ok({});
    case 'tools/list': return ok({ tools: TOOLS });
    case 'tools/call': {
      const name = msg.params?.name;
      const args = msg.params?.arguments ?? {};
      if (name !== 'get_team_notes' && name !== 'search_team_notes') return rpcError(msg.id, -32602, `Unknown tool: ${name}`);
      try {
        if (typeof args !== 'object' || Array.isArray(args)) throw fail(400, 'arguments must be an object.');
        if (name === 'search_team_notes' && !(typeof args.query === 'string' && args.query.trim())) throw fail(400, 'query is required.');
        const q = parseQuery({ ...args, search: name === 'search_team_notes' ? args.query : undefined });
        const feed = buildNotes(store, me, q);
        return ok({ content: [{ type: 'text', text: JSON.stringify(feed) }] });
      } catch (e) {
        if (e instanceof AuthError) return ok({ content: [{ type: 'text', text: e.message }], isError: true });
        console.error('notes feed failed:', e);
        return ok({ content: [{ type: 'text', text: 'The notes could not be read.' }], isError: true });
      }
    }
    default: return rpcError(msg.id, -32601, `Method not found: ${msg.method}`);
  }
}

export function mountNotes(app: Hono, { store }: { store: Store }) {
  const uses = new Map<string, { n: number; since: number }>();

  /** The player a notes key belongs to, or a 401. Called before the workspace's sign-in guard. */
  const keyPlayer = (c: Context): Player => {
    const raw = c.req.header('authorization')?.replace(/^Bearer\s+/i, '') ?? '';
    if (!raw.startsWith(NOTES_KEY_PREFIX)) throw fail(401, 'Send a notes key: make one on your profile page.');
    const k = store.get<NotesKey>('notesKeys', sha(raw));
    const p = k && store.get<Player>('players', k.playerId);
    if (!k || !p || p.disabled || !hasLogin(p)) throw fail(401, 'That notes key was revoked or is not valid.');
    const t = Date.now();
    const u = uses.get(k.id);
    if (!u || t - u.since > 60e3) uses.set(k.id, { n: 1, since: t });
    else if (++u.n > PER_MINUTE) throw fail(429, 'Too many requests with this key. Wait a minute.');
    // Record use at most once a minute.
    if (!k.lastUsedAt || t - Date.parse(k.lastUsedAt) > 60e3) store.put<NotesKey>('notesKeys', { ...k, lastUsedAt: now() });
    return p;
  };

  const feed = (c: Context) => {
    const me = keyPlayer(c);
    const q = parseQuery(c.req.query());
    const data = buildNotes(store, me, q);
    c.header('cache-control', 'no-store');
    return c.req.query('as') === 'md' ? c.text(notesMarkdown(data)) : c.json(data);
  };
  const mcp = async (c: Context) => {
    const me = keyPlayer(c);
    let body: unknown;
    try { body = await c.req.json(); } catch { return c.json(rpcError(null, -32700, 'Parse error.'), 400); }
    c.header('cache-control', 'no-store');
    // Batches were dropped from MCP (2025-06-18) and would let one request build the feed many times.
    if (Array.isArray(body)) return c.json(rpcError(null, -32600, 'Send one JSON-RPC message per request.'), 400);
    const reply = handleRpc(store, me, body as Rpc);
    return reply ? c.json(reply) : c.body(null, 202);
  };
  // No server-sent stream and no sessions: say so to clients that ask.
  const noStream = (c: Context) => c.json({ error: 'This MCP server answers POST requests only.' }, 405, { allow: 'POST' });

  app.get('/api/notes/feed', feed);
  app.post('/api/notes/mcp', mcp);
  app.on(['GET', 'DELETE'], '/api/notes/mcp', noStream);
}

/** The profile page's key list, new key, revoke and download. Behind the normal sign-in. */
export function mountNotesKeys(app: Hono, { store }: { store: Store }) {
  const me = (c: Context): Player => {
    const p = c.get('player');
    if (!p) throw fail(403, 'Notes keys need a profile. Sign in with your own name.');
    return p;
  };
  const mine = (p: Player) => store.all<NotesKey>('notesKeys').filter((k) => k.playerId === p.id);
  const view = (k: NotesKey) => ({ id: k.ref, label: k.label, createdAt: k.createdAt, lastUsedAt: k.lastUsedAt ?? null });

  app.get('/api/auth/notes-keys', (c) => c.json(mine(me(c)).map(view)));
  app.post('/api/auth/notes-keys', async (c) => {
    const p = me(c);
    let b: any = {};
    try { b = await c.req.json(); } catch { /* no body: default label */ }
    const label = typeof b?.label === 'string' && b.label.trim() ? b.label.trim().slice(0, LABEL_MAX) : 'My LLM';
    const key = `${NOTES_KEY_PREFIX}${randomBytes(32).toString('base64url')}`;
    const saved = store.transaction(() => {
      if (mine(p).length >= MAX_NOTES_KEYS) throw fail(400, `At most ${MAX_NOTES_KEYS} keys. Revoke one first.`);
      return store.put<NotesKey>('notesKeys', { id: sha(key), ref: randomUUID(), playerId: p.id, label, createdAt: now() });
    });
    // The key itself is shown once: only its hash is stored.
    return c.json({ ...view(saved), key }, 201);
  });
  app.delete('/api/auth/notes-keys/:id', (c) => {
    const p = me(c);
    const k = mine(p).find((x) => x.ref === c.req.param('id'));
    if (!k) throw fail(404, 'Key not found.');
    store.delete('notesKeys', k.id);
    return c.json({ ok: true });
  });
  app.get('/api/auth/notes/export', (c) => {
    const p = me(c);
    const data = buildNotes(store, p, parseQuery(c.req.query()));
    c.header('cache-control', 'no-store');
    if (c.req.query('as') === 'md') {
      c.header('content-disposition', 'attachment; filename="team-notes.md"');
      return c.text(notesMarkdown(data));
    }
    return c.json(data);
  });
}
