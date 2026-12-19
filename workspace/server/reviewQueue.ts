/**
 * The daily Review queue. Each finished recorded match is ranked once for decisions worth a second
 * look (a long think, the redo after a takeback, the last turns of a game tagged with a loss
 * reason), and every teammate gets a few of them a day. Several teammates get the same spot, so
 * blind answers pile up on it and can be compared; nobody gets a spot from a match they played.
 */
import type { Match, Player } from '../shared/model.ts';
import type { IndexEntry, Review, ReviewAnswer } from '../shared/review.ts';
import { AGREEMENT } from '../shared/review.ts';
import { hasLogin } from './auth.ts';
import type { Store } from './store.ts';

export interface QueueOptions {
  /** New spots per teammate per day. 0 turns the queue off. */
  perDay?: number;
  /** The most teammates one spot is put in front of. */
  maxAsked?: number;
  /** The day boundary, as an IANA zone. */
  timeZone?: string;
}

export interface Candidate { ordinal: number; line: number; actor: number; game: number; turn: number; score: number; reasons: string[]; used?: boolean; fails?: number }
interface Scan { id: string; at: string; candidates: Candidate[]; error?: string; fails?: number }
type AutoReview = Review & { auto: NonNullable<Review['auto']> };

const DECISIONS = new Set(['Priority', 'DeclareAttackers', 'DeclareBlockers']);
/** A think counts as long past this many seconds, and past three times the player's usual. */
const LONG_THINK_MS = 15_000;
const PER_LOG = 6;
const MIN_PACE = 5;

const median = (xs: number[]) => {
  if (!xs.length) return 0;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.floor(s.length / 2)];
};

/**
 * The decisions in one log worth a review, best first. Only priority, attack and block decisions
 * that replayed cleanly and were not taken back can be reviewed. At most one per player per turn.
 */
export function rankDecisions(decisions: IndexEntry[], match?: Pick<Match, 'games'>): Candidate[] {
  const ok = (d: IndexEntry) => d.verified && !d.taken_back && DECISIONS.has(d.prompt ?? '');
  const usual = new Map<number, number>();
  for (const actor of new Set(decisions.map((d) => d.actor))) {
    // A pace needs a few decisions to go on; until then only the fixed bar applies.
    const times = decisions.filter((d) => d.actor === actor && ok(d) && d.ms !== undefined).map((d) => d.ms!);
    if (times.length >= MIN_PACE) usual.set(actor, median(times));
  }
  const scored = new Map<number, Candidate>();
  const add = (d: IndexEntry, score: number, reason: string) => {
    const c = scored.get(d.ordinal) ?? { ordinal: d.ordinal, line: d.line, actor: d.actor, game: d.game, turn: d.turn, score: 0, reasons: [] };
    c.score += score;
    if (!c.reasons.includes(reason)) c.reasons.push(reason);
    scored.set(d.ordinal, c);
  };

  // Long thinks, against the player's own pace.
  for (const d of decisions) {
    if (!ok(d) || d.ms === undefined) continue;
    const bar = Math.max(LONG_THINK_MS, 3 * (usual.get(d.actor) ?? 0));
    if (d.ms >= bar) add(d, Math.min(3, d.ms / bar), 'long think');
  }
  // The decision made again after a takeback: the first clean one by whoever took it back.
  for (let i = 0; i < decisions.length; i++) {
    if (!decisions[i].taken_back || decisions[i - 1]?.taken_back) continue;
    const who = decisions[i].actor;
    let j = i;
    while (j < decisions.length && decisions[j].taken_back) j++;
    const redo = decisions.slice(j).find((d) => d.actor === who);
    if (redo && ok(redo)) add(redo, 3, 'after a takeback');
  }
  // The loser's own last two turns of a game tagged with why it was lost. Turns alternate from
  // the player on the play (turn 1); seat 0 is side A.
  for (const g of match?.games ?? []) {
    if (!g.lossReason || g.winner === 'draw') continue;
    const loser = g.winner === 'a' ? 1 : 0;
    const loserOnPlay = (loser === 0) === g.aOnPlay;
    const ownTurn = (t: number) => (t % 2 === 1) === loserOnPlay;
    const mine = decisions.filter((d) => d.game === g.number && d.actor === loser && ownTurn(d.turn));
    const turns = [...new Set(mine.map((d) => d.turn))].sort((a, b) => b - a).slice(0, 2);
    for (const d of mine) if (ok(d) && turns.includes(d.turn)) add(d, 1, 'late in a lost game');
  }

  // A pass with nothing else to say about it is not worth a slot; keep the best per player and turn.
  const best = new Map<string, Candidate>();
  for (const c of scored.values()) {
    if (c.score < 1) continue;
    const k = `${c.game}:${c.turn}:${c.actor}`;
    const held = best.get(k);
    if (!held || c.score > held.score) best.set(k, c);
  }
  return [...best.values()].sort((a, b) => b.score - a.score || a.ordinal - b.ordinal).slice(0, PER_LOG);
}

/** The calendar day in the team's time zone, e.g. 2026-12-16. */
export const dayIn = (timeZone: string, at = new Date()) =>
  new Intl.DateTimeFormat('en-CA', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(at);

interface FillCtx {
  store: Store;
  indexOf: (recordId: string) => Promise<{ decisions: IndexEntry[] }>;
  createReview: (o: { recordId: string; ordinal: number; line?: number; assignedTo: string[]; auto?: Review['auto'] }) => Promise<Review>;
  /** Called after the queue changes, to open Questions for spots that split. */
  afterFill?: () => void;
  logPath: (recordId: string) => string | undefined;
  matchOf: (recordId: string) => Match | undefined;
  /** The match, or the one it was before it was deleted. */
  filedAs: (recordId: string) => Match | undefined;
  /** Whether this player played in the recorded game: they saw the hidden cards, so never blind. */
  playedIn: (recordId: string, name: string) => boolean;
  options?: QueueOptions;
  now?: Date;
}

/** The game server could not be reached (or isn't set up): stop the run and try next hour. */
const unreachable = (e: unknown) => !!(e as { unreachable?: boolean })?.unreachable;
/** It said this can't be replayed: set it aside now. Any other failure is set aside after a few runs. */
const unreplayable = (e: unknown) => [400, 404, 413, 422].includes((e as { status?: number })?.status ?? 0);
const MAX_FAILS = 3;

let running: Promise<FillResult> | undefined;
type FillResult = { scanned: number; created: number; assigned: number; error?: string };

/** Rank any newly finished matches, then top up each teammate's queue for today. One run at a time. */
export function fillReviewQueues(ctx: FillCtx): Promise<FillResult> {
  running ??= fill(ctx).finally(() => { running = undefined; });
  return running;
}

async function fill(ctx: FillCtx): Promise<FillResult> {
  const { store } = ctx;
  const perDay = ctx.options?.perDay ?? 2;
  const maxAsked = ctx.options?.maxAsked ?? 6;
  const today = dayIn(ctx.options?.timeZone ?? 'America/Los_Angeles', ctx.now);
  const out: FillResult = { scanned: 0, created: 0, assigned: 0 };
  if (perDay <= 0) return out;

  /** The players kept this match to themselves ("players only"): none of it goes to teammates. */
  const kept = (recordId: string) => ctx.filedAs(recordId)?.replayAccess === 'players';
  // Rank each finished match's log once.
  const logs = store.all<{ recordId: string; engine?: string }>('decisionLogs').filter((l) => (l.engine ?? 'phase-rs') === 'phase-rs');
  for (const { recordId } of logs) {
    const prior = store.get<Scan>('reviewScans', recordId);
    if (prior && !(prior.error && (prior.fails ?? 0) < MAX_FAILS)) continue;
    const match = ctx.matchOf(recordId);
    // A match its players kept to themselves is not ranked now; it is if they open it later.
    if (!match?.complete || kept(recordId) || !ctx.logPath(recordId)) continue;
    try {
      const { decisions } = await ctx.indexOf(recordId);
      store.put<Scan>('reviewScans', { id: recordId, at: new Date().toISOString(), candidates: rankDecisions(decisions, match) });
    } catch (e: any) {
      // An unreachable server is tried next time. A log it can't replay is set aside, at once or
      // after a few runs; the other logs carry on.
      if (unreachable(e)) { ctx.afterFill?.(); return { ...out, error: String(e?.message ?? e) }; }
      const fails = unreplayable(e) ? MAX_FAILS : (prior?.fails ?? 0) + 1;
      store.put<Scan>('reviewScans', { id: recordId, at: new Date().toISOString(), candidates: [], error: String(e?.message ?? e), fails });
      continue;
    }
    out.scanned++;
  }

  const reviews = () => store.all<Review>('reviews');
  const used = new Set(reviews().map((r) => `${r.recordId}:${r.ordinal}`));
  const pool = store.all<Scan>('reviewScans')
    .flatMap((s) => s.candidates.map((c) => ({ recordId: s.id, ...c })))
    // A spot made once is never made again, even after its review is removed.
    .filter((c) => !c.used && !used.has(`${c.recordId}:${c.ordinal}`) && !kept(c.recordId))
    .sort((a, b) => b.score - a.score);
  const answered = (reviewId: string, playerId: string) => !!store.get<ReviewAnswer>('reviewAnswers', `${reviewId}:${playerId}`);
  const played = (recordId: string, p: Player) => ctx.playedIn(recordId, p.name);
  // The match's own players aren't blind, so their answers don't count toward agreement here either.
  const blindAnswers = (r: Review) => store.all<ReviewAnswer>('reviewAnswers')
    .filter((a) => a.reviewId === r.id && a.first && !ctx.playedIn(r.recordId, store.get<Player>('players', a.playerId)?.name ?? '')).length;

  const team = store.all<Player>('players').filter((p) => hasLogin(p) && !p.disabled);
  for (const p of team) {
    const auto = () => reviews().filter((r): r is AutoReview => !!r.auto);
    let need = perDay - auto().filter((r) => r.auto.assigned?.[p.id] === today).length;
    while (need > 0) {
      // First, spots others already have, so answers pile up where they can be compared.
      const open = auto()
        // A split already filed is public, so nobody new is asked to answer it blind.
        .filter((r) => !kept(r.recordId) && !r.resolution && !r.splitQuestionId && !r.assignedTo.includes(p.id) && r.assignedTo.length < maxAsked && r.createdBy !== p.id && !answered(r.id, p.id) && !played(r.recordId, p))
        .sort((a, b) => Number(blindAnswers(a) >= AGREEMENT.minAnswers) - Number(blindAnswers(b) >= AGREEMENT.minAnswers) || (b.auto.score ?? 0) - (a.auto.score ?? 0))[0];
      if (open) {
        store.put<Review>('reviews', { ...open, assignedTo: [...open.assignedTo, p.id], auto: { ...open.auto, assigned: { ...open.auto.assigned, [p.id]: today } } });
        out.assigned++; need--;
        continue;
      }
      // Then a new spot from the ranking.
      const i = pool.findIndex((c) => !played(c.recordId, p));
      if (i < 0) break;
      const [c] = pool.splice(i, 1);
      const mark = (change: Partial<Candidate> | 'drop') => {
        const scan = store.get<Scan>('reviewScans', c.recordId);
        if (scan) store.put<Scan>('reviewScans', { ...scan, candidates: change === 'drop' ? scan.candidates.filter((x) => x.ordinal !== c.ordinal) : scan.candidates.map((x) => (x.ordinal === c.ordinal ? { ...x, ...change } : x)) });
      };
      try {
        await ctx.createReview({ recordId: c.recordId, ordinal: c.ordinal, line: c.line, assignedTo: [p.id], auto: { reasons: c.reasons, score: c.score, assigned: { [p.id]: today } } });
        mark({ used: true });
        out.created++; out.assigned++; need--;
      } catch (e: any) {
        // Server down: stop, try next hour. Can't be replayed: drop it, at once or after a few runs.
        if (unreachable(e)) { ctx.afterFill?.(); return { ...out, error: String(e?.message ?? e) }; }
        const fails = (c.fails ?? 0) + 1;
        if (unreplayable(e) || fails >= MAX_FAILS) mark('drop'); else mark({ fails });
      }
    }
  }
  ctx.afterFill?.();
  return out;
}
