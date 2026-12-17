/**
 * Blind decision review.
 *
 * A curator picks one decision from a recorded engine match. The Phase server replays the log
 * and returns that seat's view of the position (an allowlisted projection: no seed, no raw log,
 * no other seat's private cards) plus the reveal: what was played, what followed, the result.
 * The workspace stores both and hands out the reveal only to someone who has committed an answer
 * (or chosen to see it without one), or who picked the decision.
 *
 * Prompts never carry the record id or a link to the match. Raw logs are admin-only. Members can
 * still read match results on the Matches pages, so the blinding is on trust for them.
 */
import type { Context, Hono } from 'hono';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import type { CardIndex, CardInfo } from '../shared/cards.ts';
import type { Match, Player, Question } from '../shared/model.ts';
import {
  CONFIDENCE, DEFAULT_QUESTION, OUTCOMES, reviewTitle,
  type Answer, type Confidence, type IndexEntry, type Outcome, type Review, type ReviewAnswer, type ReviewPrompt, type ReviewReveal,
} from '../shared/review.ts';
import { AuthError } from './auth.ts';
import type { Store } from './store.ts';

export interface PhaseReviewOptions {
  /** phase-server base URL, e.g. the Railway private domain. Review is off without it. */
  url?: string;
  /** phase-server's PHASE_WORKSPACE_TOKEN (the team password). */
  token?: string;
  fetch?: typeof fetch;
}

interface Ctx {
  store: Store;
  cards: CardIndex;
  phase?: PhaseReviewOptions;
  /** Path of a stored gzipped decision log, if there is one. */
  logPath: (recordId: string) => string | undefined;
  authRequired: () => boolean;
}

const fail = (status: number, msg: string) => new AuthError(status, msg);
const now = () => new Date().toISOString();
const MAX_TEXT = 2000;

export function mountReviews(app: Hono, ctx: Ctx) {
  const { store, cards, phase } = ctx;
  const doFetch = phase?.fetch ?? fetch;

  // ---------- who is asking ----------
  const playerOf = (c: Context): Player | undefined => c.get('player');
  /** Scripts with the team password, or an open workspace with no sign-in: they see everything. */
  const isLegacy = (c: Context) => !!c.get('legacy') || !ctx.authRequired();
  const isAdmin = (c: Context) => isLegacy(c) || !!playerOf(c)?.admin;
  const mustPlayer = (c: Context) => {
    const p = playerOf(c);
    if (!p) throw fail(403, 'Answering needs a profile. Sign in with your own name.');
    return p;
  };

  // ---------- Phase server ----------
  const logBytes = (recordId: string) => {
    const file = ctx.logPath(recordId);
    if (!file) throw fail(404, 'Decision log not found.');
    try { return readFileSync(file); } catch { throw fail(404, 'Decision log not found.'); }
  };
  const callPhase = async (path: string, body: Buffer) => {
    if (!phase?.url) throw fail(503, 'Review needs the game server: set PHASE_SERVER_URL.');
    let res: Response;
    try {
      res = await doFetch(`${phase.url.replace(/\/$/, '')}${path}`, {
        method: 'POST',
        headers: { 'content-type': 'application/gzip', ...(phase.token ? { authorization: `Bearer ${phase.token}` } : {}) },
        body: new Uint8Array(body),
      });
    } catch {
      throw fail(502, 'The game server did not answer.');
    }
    const data: any = await res.json().catch(() => ({}));
    if (res.status === 422) throw fail(422, `Position unavailable: ${data.reason ?? 'replay failed'}`);
    if (!res.ok) throw fail(502, `The game server refused: ${data.error ?? res.status}`);
    return data;
  };
  const digest = (buf: Buffer) => createHash('sha256').update(buf).digest('hex');
  const indexCache = new Map<string, { decisions: IndexEntry[] }>();

  // ---------- views ----------
  const answersOf = (reviewId: string) => store.all<ReviewAnswer>('reviewAnswers').filter((a) => a.reviewId === reviewId);
  const answerOf = (reviewId: string, playerId?: string) => (playerId ? store.get<ReviewAnswer>('reviewAnswers', `${reviewId}:${playerId}`) : undefined);
  const nameOf = (playerId?: string) => (playerId ? store.get<Player>('players', playerId)?.name ?? '' : '');
  // Logs are replayed on the Phase server, so they are Phase logs; another engine's match can
  // share the record id.
  const matchOf = (recordId: string) => store.all<Match>('matches').find((m) => m.engine?.name === 'phase-rs' && m.engine.recordId === recordId);

  /** Card data for every name the person may see, for images. */
  const cardsFor = (prompt: ReviewPrompt) => {
    const names = new Set<string>();
    const b = prompt.board;
    for (const side of [b.you, b.opponent]) for (const z of [side.hand, side.graveyard, side.exile, side.battlefield]) for (const x of z) if (x.name) names.add(x.name);
    for (const s of b.stack) if (s.name) names.add(s.name);
    const out: Record<string, CardInfo> = {};
    for (const n of names) { const ci = cards.get(n); if (ci) out[n] = ci; }
    return out;
  };

  const summary = (r: Review, c: Context) => {
    const me = playerOf(c);
    const mine = answerOf(r.id, me?.id);
    const all = answersOf(r.id);
    return {
      id: r.id,
      title: reviewTitle(r.prompt),
      question: r.question,
      createdAt: r.createdAt,
      picked: !!me && r.createdBy === me.id,
      forMe: !!me && (r.assignedTo.length === 0 || r.assignedTo.includes(me.id)),
      answered: !!mine,
      answerCount: all.filter((a) => a.first).length,
      resolved: r.resolution?.outcome,
    };
  };

  const view = (r: Review, c: Context) => {
    const me = playerOf(c);
    const mine = answerOf(r.id, me?.id);
    const picked = !!me && r.createdBy === me.id;
    // The reveal boundary: only after an answer (or a deliberate skip), or for whoever picked it.
    const seesPlay = isLegacy(c) || picked || !!mine;
    const seesRest = isLegacy(c) || picked || !!mine?.restAt;
    const out: Record<string, unknown> = {
      ...summary(r, c),
      prompt: r.prompt,
      cards: cardsFor(r.prompt),
      assignedTo: r.assignedTo.map((id) => ({ id, name: nameOf(id) })),
      mine: mine ? { first: mine.first, revisions: mine.revisions } : undefined,
      canAnswer: !!me && !picked,
      canResolve: isAdmin(c) && seesPlay,
    };
    if (seesPlay) {
      out.reveal = seesRest ? r.reveal : { played: r.reveal.played };
      out.answers = answersOf(r.id).filter((a) => a.first).map((a) => ({
        player: nameOf(a.playerId), first: a.first, latest: a.revisions.at(-1),
      }));
      out.resolution = r.resolution && { ...r.resolution, by: nameOf(r.resolution.by) };
      if (picked || isAdmin(c)) {
        const m = matchOf(r.recordId);
        out.source = { matchId: m?.id, sessionId: m?.sessionId, seat: r.seat, player: r.seat === 0 ? m?.aPlayer : m?.bPlayer };
      }
    }
    return out;
  };

  const mustReview = (id: string) => {
    const r = store.get<Review>('reviews', id);
    if (!r) throw fail(404, 'Review not found.');
    return r;
  };
  const body = async (c: Context): Promise<any> => {
    try { const b = await c.req.json(); return b && typeof b === 'object' ? b : {}; } catch { throw fail(400, 'Body must be JSON.'); }
  };
  const text = (v: unknown, what: string, required = false) => {
    const s = typeof v === 'string' ? v.trim() : '';
    if (required && !s) throw fail(400, `${what} is required.`);
    if (s.length > MAX_TEXT) throw fail(400, `${what} is too long.`);
    return s;
  };

  // ---------- picking a decision (curator) ----------
  /** Recorded matches that have a decision log. */
  app.get('/api/review/logs', (c) => {
    const logs = store.all<{ recordId: string; engine?: string; receivedAt: string; player?: string; bot?: string }>('decisionLogs').filter((l) => (l.engine ?? 'phase-rs') === 'phase-rs');
    const out = logs.map((l) => {
      const m = matchOf(l.recordId);
      // A game against the bot has no match: its log names the player.
      const players = l.bot ? [l.player ?? 'Seat 1', 'Bot'] : [m?.aPlayer ?? 'Seat 1', m?.bPlayer ?? 'Seat 2'];
      return { recordId: l.recordId, receivedAt: l.receivedAt, matchId: m?.id, players, games: m?.games.length ?? 0 };
    });
    return c.json(out.sort((a, b) => b.receivedAt.localeCompare(a.receivedAt)));
  });

  /** Every decision in one log. Whoever looks at this sees how the game went. */
  app.get('/api/review/logs/:recordId', async (c) => {
    const recordId = c.req.param('recordId');
    const buf = logBytes(recordId);
    const key = `${recordId}:${digest(buf)}`;
    let index = indexCache.get(key);
    if (!index) { index = await callPhase('/review/index', buf) as { decisions: IndexEntry[] }; indexCache.set(key, index); }
    const m = matchOf(recordId);
    return c.json({ recordId, players: [m?.aPlayer ?? 'Seat 1', m?.bPlayer ?? 'Seat 2'], decisions: index.decisions });
  });

  app.post('/api/reviews', async (c) => {
    const b = await body(c);
    const recordId = text(b.recordId, 'recordId', true);
    if (!Number.isInteger(b.ordinal) || b.ordinal < 0) throw fail(400, 'ordinal must be a whole number.');
    if (b.line !== undefined && (!Number.isInteger(b.line) || b.line < 1)) throw fail(400, 'line must be a whole number.');
    const assignedTo: string[] = Array.isArray(b.assignedTo) ? b.assignedTo.filter((x: unknown) => typeof x === 'string') : [];
    for (const id of assignedTo) if (!store.get('players', id)) throw fail(400, 'Unknown player in assignedTo.');
    const buf = logBytes(recordId);
    const qs = `ordinal=${b.ordinal}${b.line ? `&line=${b.line}` : ''}`;
    const pos = await callPhase(`/review/position?${qs}`, buf) as { ordinal: number; line: number; seat: number; prompt: ReviewPrompt; reveal: ReviewReveal };
    // Keep only the fields the prompt is allowed to have.
    const prompt: ReviewPrompt = { v: pos.prompt.v, board: pos.prompt.board, history: pos.prompt.history ?? [], ...(pos.prompt.history_partial ? { history_partial: true } : {}) };
    const reveal: ReviewReveal = { played: pos.reveal.played ?? [], continuation: pos.reveal.continuation ?? [], game_result: pos.reveal.game_result, match_result: pos.reveal.match_result };
    const r: Review = {
      id: store.newId(), recordId, logDigest: digest(buf), ordinal: pos.ordinal, line: pos.line, seat: pos.seat,
      question: text(b.question, 'Question') || DEFAULT_QUESTION, prompt, reveal, assignedTo,
      createdBy: playerOf(c)?.id, createdAt: now(),
    };
    store.put('reviews', r);
    return c.json(view(r, c), 201);
  });

  // ---------- answering (reviewer) ----------
  app.get('/api/reviews', (c) => c.json(store.all<Review>('reviews').map((r) => summary(r, c)).reverse()));
  app.get('/api/reviews/:id', (c) => c.json(view(mustReview(c.req.param('id')), c)));

  app.post('/api/reviews/:id/answer', async (c) => {
    const r = mustReview(c.req.param('id'));
    const me = mustPlayer(c);
    if (r.createdBy === me.id) throw fail(400, 'You picked this decision, so you already know the answer.');
    const b = await body(c);
    const confidence = b.confidence as Confidence;
    if (!CONFIDENCE.includes(confidence)) throw fail(400, 'Confidence must be low, medium or high.');
    const answer: Answer = { line: text(b.line, 'Your play', true), why: text(b.why, 'Why'), confidence, at: now() };
    const id = `${r.id}:${me.id}`;
    const existing = store.get<ReviewAnswer>('reviewAnswers', id);
    // The first answer stays as committed; anything later, or anything after a skip, is a revision.
    if (!existing) store.put<ReviewAnswer>('reviewAnswers', { id, reviewId: r.id, playerId: me.id, first: answer, revisions: [], seenAt: now() });
    else store.put<ReviewAnswer>('reviewAnswers', { ...existing, revisions: [...existing.revisions, answer] });
    return c.json(view(r, c));
  });

  /** See the play without answering. Recorded, so it doesn't count as a blind answer later. */
  app.post('/api/reviews/:id/skip', (c) => {
    const r = mustReview(c.req.param('id'));
    const me = mustPlayer(c);
    const id = `${r.id}:${me.id}`;
    if (!store.get('reviewAnswers', id)) store.put<ReviewAnswer>('reviewAnswers', { id, reviewId: r.id, playerId: me.id, revisions: [], seenAt: now() });
    return c.json(view(r, c));
  });

  /** What happened after the play, and the result. Only after the play itself was shown. */
  app.post('/api/reviews/:id/rest', (c) => {
    const r = mustReview(c.req.param('id'));
    const me = playerOf(c);
    const a = answerOf(r.id, me?.id);
    if (a && !a.restAt) store.put<ReviewAnswer>('reviewAnswers', { ...a, restAt: now() });
    else if (!a && !(me && r.createdBy === me.id) && !isLegacy(c)) throw fail(403, 'Answer first.');
    return c.json(view(r, c));
  });

  // ---------- resolving (captain) ----------
  app.post('/api/reviews/:id/resolve', async (c) => {
    const r = mustReview(c.req.param('id'));
    if (!isAdmin(c)) throw fail(403, 'Admins only.');
    const b = await body(c);
    if (b.outcome === null) { delete r.resolution; store.put('reviews', r); return c.json(view(r, c)); }
    if (!Object.hasOwn(OUTCOMES, b.outcome)) throw fail(400, 'Outcome must be keep, guide, drill or rule.');
    const questionId = typeof b.questionId === 'string' && b.questionId ? b.questionId : undefined;
    if (questionId && !store.get<Question>('questions', questionId)) throw fail(400, 'Unknown question.');
    r.resolution = { outcome: b.outcome as Outcome, note: text(b.note, 'Note'), owner: text(b.owner, 'Owner') || undefined, questionId, by: playerOf(c)?.id, at: now() };
    store.put('reviews', r);
    return c.json(view(r, c));
  });

  app.delete('/api/reviews/:id', (c) => {
    const r = mustReview(c.req.param('id'));
    const me = playerOf(c);
    if (!isAdmin(c) && !(me && r.createdBy === me.id)) throw fail(403, 'Only whoever picked it or an admin can remove it.');
    store.transaction(() => {
      for (const a of answersOf(r.id)) store.delete('reviewAnswers', a.id);
      store.delete('reviews', r.id);
    });
    return c.json({ ok: true });
  });

  return { isAdmin };
}
