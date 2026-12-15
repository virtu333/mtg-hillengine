/**
 * Mulligan practice (shared/hands.ts): hands dealt on a deck's Hands tab or added from games,
 * example hands for sideboard guides, and hands put to the team on the Review page.
 *
 * Asking the team is blind: the Review list carries only the seven and the game it was seen in.
 * What the asker did and wrote, and the other answers, come back once you have answered.
 * Members can still open the deck's Hands tab, so the blinding is on trust, as for game reviews.
 */
import type { Context, Hono } from 'hono';
import type { CardIndex, CardInfo } from '../shared/cards.ts';
import type { Deck, DeckVersion, Guide, Player } from '../shared/model.ts';
import { branchFor, cardsOf, deckForGame, keptSize, MAX_MULLIGANS, overPool, type Hand, type HandAnswer } from '../shared/hands.ts';
import { AuthError } from './auth.ts';
import type { Store } from './store.ts';

interface Ctx {
  store: Store;
  cards: CardIndex;
  isAdmin: (c: Context) => boolean;
}

const fail = (status: number, msg: string) => new AuthError(status, msg);
const now = () => new Date().toISOString();
const MAX_NOTE = 2000;
const MAX_TAGS = 12;
const MAX_DECK_NOTES = 20000;

/** A deck's free mulligan notes. The id is the deck's. */
interface DeckHandNotes { id: string; text: string; by?: string; updatedAt?: string }

// eslint-disable-next-line @typescript-eslint/no-explicit-any
async function body(c: Context): Promise<any> {
  try { const b = await c.req.json(); return b && typeof b === 'object' ? b : {}; } catch { throw fail(400, 'Body must be JSON.'); }
}

const cleanTags = (v: unknown): string[] => {
  if (v === undefined) return [];
  if (!Array.isArray(v)) throw fail(400, 'Tags must be a list.');
  const out: string[] = [];
  for (const t of v) {
    const s = String(t ?? '').trim().slice(0, 40);
    if (s && !out.some((x) => x.toLowerCase() === s.toLowerCase())) out.push(s);
  }
  if (out.length > MAX_TAGS) throw fail(400, `At most ${MAX_TAGS} tags.`);
  return out;
};
const cleanNote = (v: unknown) => {
  const s = String(v ?? '').trim();
  if (s.length > MAX_NOTE) throw fail(400, `Notes are limited to ${MAX_NOTE} characters.`);
  return s;
};
const cleanOpponent = (v: unknown) => String(v ?? '').trim().slice(0, 80) || 'unknown';
const cleanWon = (v: unknown) => {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'boolean') throw fail(400, 'won must be true, false or null.');
  return v;
};

export function mountHands(app: Hono, ctx: Ctx) {
  const { store } = ctx;
  /** Card data for the cards these hands hold, for images. */
  const cardsFor = (names: Iterable<string>) => {
    const out: Record<string, CardInfo> = {};
    for (const n of names) { const ci = ctx.cards.get(n); if (ci) out[n] = ci; }
    return out;
  };
  const mustGet = <T>(col: Parameters<Store['get']>[0], id: unknown, what: string): T => {
    const d = typeof id === 'string' ? store.get<T>(col, id) : undefined;
    if (!d) throw fail(404, `${what} not found.`);
    return d;
  };
  const playerOf = (c: Context): Player | undefined => c.get('player');
  /** The newest guide of a version: new versions start with a copy of their parent's. */
  const guideOf = (versionId: string) => store.all<Guide>('guides').filter((g) => g.deckVersionId === versionId).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))[0];

  /** Everything a request may set on a hand, checked against the list it was dealt from. */
  const checkHand = (b: any, v: DeckVersion) => {
    const side = b.side === 'draw' ? 'draw' : b.side === 'play' ? 'play' : null;
    if (!side) throw fail(400, 'side must be "play" or "draw".');
    const game = Number(b.game ?? 1);
    if (![1, 2, 3].includes(game)) throw fail(400, 'game must be 1, 2 or 3.');
    const mulligans = Number(b.mulligans ?? 0);
    if (!Number.isInteger(mulligans) || mulligans < 0 || mulligans > MAX_MULLIGANS) throw fail(400, `mulligans must be a whole number from 0 to ${MAX_MULLIGANS}.`);
    if (!Array.isArray(b.seen) || !b.seen.length) throw fail(400, 'seen must list at least one seven.');
    if (mulligans + b.seen.length - 1 > MAX_MULLIGANS) throw fail(400, `That is more than ${MAX_MULLIGANS} mulligans.`);
    // Game 1 draws from the main deck; after sideboarding any of the 75 can be in the deck.
    const pool = game === 1 ? v.main : [...v.main, ...v.side];
    const seen: string[][] = b.seen.map((s: unknown, i: number) => {
      if (!Array.isArray(s) || s.length !== 7 || !s.every((n) => typeof n === 'string' && n.trim())) throw fail(400, `Hand ${i + 1} must be seven card names.`);
      const names = s.map((n: string) => n.trim());
      const over = overPool(names, pool);
      if (over.length) throw fail(400, `Hand ${i + 1} has cards the ${game === 1 ? 'main deck' : 'list'} doesn't: ${over.join(', ')}.`);
      return names;
    });
    if (typeof b.kept !== 'boolean') throw fail(400, 'kept must be true or false.');
    const kept: boolean = b.kept;
    const bottom: string[] = Array.isArray(b.bottom) ? b.bottom.map((n: unknown) => String(n).trim()) : [];
    const last = seen.at(-1)!;
    const need = kept ? 7 - keptSize({ mulligans, seen }) : 0;
    if (bottom.length !== need) throw fail(400, kept ? `A hand kept after ${need} mulligan${need === 1 ? '' : 's'} puts ${need} card${need === 1 ? '' : 's'} on the bottom.` : 'A mulliganed hand puts nothing on the bottom.');
    if (overPool(bottom, last.map((name) => ({ name, qty: 1 }))).length) throw fail(400, 'The bottom cards must come from the kept hand.');
    return { side, game: game as 1 | 2 | 3, mulligans, seen, kept, bottom } as const;
  };

  const deckOfVersion = (v: DeckVersion) => mustGet<Deck>('decks', v.deckId, 'Deck');

  // ---------- dealing ----------
  /** The 60 to deal from for a game: game 1's main deck, or the guide's plan for this matchup. */
  app.get('/api/versions/:id/deal', (c) => {
    const v = mustGet<DeckVersion>('versions', c.req.param('id'), 'Version');
    const opponent = cleanOpponent(c.req.query('opponent'));
    const side = c.req.query('side') === 'draw' ? 'draw' : 'play';
    const game = Number(c.req.query('game') ?? 1) > 1 ? 2 : 1;
    const branch = game > 1 ? branchFor(guideOf(v.id)?.branches ?? [], opponent, side) : undefined;
    const deck = deckForGame(v, branch, game);
    return c.json({ cards: cardsOf(deck), plan: branch ? { ins: branch.ins, outs: branch.outs } : null });
  });

  // ---------- records ----------
  app.get('/api/decks/:id/hands', (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const hands = store.all<Hand>('hands').filter((h) => h.deckId === deck.id).sort((a, b) => b.createdAt.localeCompare(a.createdAt));
    return c.json({ hands, cards: cardsFor(new Set(hands.flatMap((h) => h.seen.flat()))) });
  });

  app.post('/api/hands', async (c) => {
    const b = await body(c);
    const v = mustGet<DeckVersion>('versions', b.versionId, 'Version');
    const deck = deckOfVersion(v);
    const source = b.source === 'added' ? 'added' : b.source === 'dealt' || b.source === undefined ? 'dealt' : null;
    if (!source) throw fail(400, 'source must be "dealt" or "added".');
    const at = now();
    const h: Hand = {
      id: store.newId(), deckId: deck.id, versionId: v.id, opponent: cleanOpponent(b.opponent), ...checkHand(b, v), source,
      ...(cleanWon(b.won) !== undefined ? { won: cleanWon(b.won) } : {}),
      note: cleanNote(b.note), tags: cleanTags(b.tags), ...(b.inGuide ? { inGuide: true } : {}), ...(b.asked ? { asked: true } : {}),
      player: playerOf(c)?.name, createdAt: at, updatedAt: at,
    };
    return c.json(store.put('hands', h), 201);
  });

  /** Notes, tags, the guide and team flags, the result and the game it was seen in. The cards stay as dealt. */
  app.patch('/api/hands/:id', async (c) => {
    const h = mustGet<Hand>('hands', c.req.param('id'), 'Hand');
    const b = await body(c);
    if (b.note !== undefined) h.note = cleanNote(b.note);
    if (b.tags !== undefined) h.tags = cleanTags(b.tags);
    if (b.inGuide !== undefined) { if (b.inGuide) h.inGuide = true; else delete h.inGuide; }
    if (b.asked !== undefined) { if (b.asked) h.asked = true; else delete h.asked; }
    if (b.won !== undefined) { const w = cleanWon(b.won); if (w === undefined) delete h.won; else h.won = w; }
    if (b.opponent !== undefined) h.opponent = cleanOpponent(b.opponent);
    if (b.side !== undefined || b.game !== undefined) {
      const v = mustGet<DeckVersion>('versions', h.versionId, 'Version');
      Object.assign(h, checkHand({ ...h, side: b.side ?? h.side, game: b.game ?? h.game }, v));
    }
    h.updatedAt = now();
    return c.json(store.put('hands', h));
  });

  app.delete('/api/hands/:id', (c) => {
    const h = mustGet<Hand>('hands', c.req.param('id'), 'Hand');
    const me = playerOf(c)?.name;
    if (h.player && me !== h.player && !ctx.isAdmin(c)) throw fail(403, `Only ${h.player} or an admin can delete this hand.`);
    return c.json({ ok: store.delete('hands', h.id) });
  });

  // ---------- the deck's own mulligan notes ----------
  /** Free notes on how to mulligan the deck, one text per deck, kept across versions. */
  app.get('/api/decks/:id/mulligan-notes', (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    return c.json(store.get<DeckHandNotes>('handNotes', deck.id) ?? { id: deck.id, text: '' });
  });
  app.put('/api/decks/:id/mulligan-notes', async (c) => {
    const deck = mustGet<Deck>('decks', c.req.param('id'), 'Deck');
    const text = String((await body(c)).text ?? '').trim();
    if (text.length > MAX_DECK_NOTES) throw fail(400, `Mulligan notes are limited to ${MAX_DECK_NOTES} characters.`);
    return c.json(store.put<DeckHandNotes>('handNotes', { id: deck.id, text, by: playerOf(c)?.name, updatedAt: now() }));
  });

  // ---------- asking the team ----------
  /** What anyone may see before answering: the seven and where it came up, not what was done with it. */
  const prompt = (h: Hand, me?: string) => {
    const deck = store.get<Deck>('decks', h.deckId);
    const mine = !!me && h.player === me;
    const answered = !!me && (h.answers ?? []).some((a) => a.player === me);
    return {
      id: h.id, deck: deck ? { id: deck.id, name: deck.name, format: deck.format } : undefined,
      opponent: h.opponent, side: h.side, game: h.game, mulligans: h.mulligans + h.seen.length - 1, cards: h.seen.at(-1)!,
      mine, answered, answers: (h.answers ?? []).length, createdAt: h.createdAt, cardInfo: cardsFor(h.seen.at(-1)!),
    };
  };
  const reveal = (h: Hand) => ({
    player: h.player, kept: h.kept, bottom: h.bottom, note: h.note, tags: h.tags,
    answers: (h.answers ?? []).map((a) => ({ player: a.player, kept: a.kept, why: a.why })),
  });
  const mayReveal = (c: Context, h: Hand) => {
    const me = playerOf(c)?.name;
    return ctx.isAdmin(c) || (!!me && (h.player === me || (h.answers ?? []).some((a) => a.player === me)));
  };

  app.get('/api/hands/asked', (c) => {
    const me = playerOf(c)?.name;
    const format = c.req.query('format');
    const decks = new Map(store.all<Deck>('decks').map((d) => [d.id, d]));
    const list = store.all<Hand>('hands').filter((h) => h.asked && (!format || (decks.get(h.deckId)?.format ?? 'standard') === format))
      .sort((a, b) => b.createdAt.localeCompare(a.createdAt)).map((h) => prompt(h, me));
    return c.json(list);
  });

  app.get('/api/hands/:id/reveal', (c) => {
    const h = mustGet<Hand>('hands', c.req.param('id'), 'Hand');
    if (!mayReveal(c, h)) throw fail(403, 'Answer first.');
    return c.json(reveal(h));
  });

  app.post('/api/hands/:id/answers', async (c) => {
    const h = mustGet<Hand>('hands', c.req.param('id'), 'Hand');
    if (!h.asked) throw fail(409, 'This hand is not asked to the team.');
    const me = playerOf(c)?.name;
    if (!me) throw fail(403, 'Answering needs a profile. Sign in with your own name.');
    if (h.player === me) throw fail(409, 'This is your own hand.');
    const b = await body(c);
    if (typeof b.kept !== 'boolean') throw fail(400, 'kept must be true or false.');
    const a: HandAnswer = { player: me, kept: b.kept, ...(cleanNote(b.why) ? { why: cleanNote(b.why) } : {}), at: now() };
    h.answers = [...(h.answers ?? []).filter((x) => x.player !== me), a];
    store.put('hands', h);
    return c.json(reveal(h));
  });
}
