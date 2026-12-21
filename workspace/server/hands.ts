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
import type { Deck, DeckVersion, Guide, Match, Player } from '../shared/model.ts';
import { branchFor, cardsOf, deckForGame, keptSize, listName, MAX_MULLIGANS, overPool, type Hand, type HandAnswer, type TableHand } from '../shared/hands.ts';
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
    // Newest first; hands saved in the same millisecond keep the order they were saved in.
    const hands = store.all<Hand>('hands').filter((h) => h.deckId === deck.id).reverse().sort((a, b) => b.createdAt.localeCompare(a.createdAt));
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
    if (b.later === false || (b.note !== undefined && h.note)) delete h.later;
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

  // ---------- opening hands from the game table ----------
  /** The engine's match key: the record id without the seed ("ABCD-3-9f2c" -> "ABCD-3"). */
  const matchKey = (recordId: string) => recordId.slice(0, Math.max(0, recordId.lastIndexOf('-')));
  const KEY = /^[A-Za-z0-9_]{1,40}-\d{1,12}$/;
  const sevenOf = (v: unknown, i: number): string[] => {
    if (!Array.isArray(v) || v.length !== 7 || !v.every((n) => typeof n === 'string' && n.trim() && n.length <= 150)) throw fail(400, `Hand ${i + 1} must be seven card names.`);
    return v.map((n: string) => n.trim());
  };
  /** The table's own view of this player's hands in a match: what they saw, and the note. */
  const tableView = (t: TableHand) => {
    const h = t.handId ? store.get<Hand>('hands', t.handId) : undefined;
    return { game: t.game, mulligans: t.mulligans, seen: t.seen, bottom: t.bottom, note: h ? h.note : t.note, later: h ? !!h.later : !!t.later, dismissed: !!t.dismissed, filed: !!h };
  };

  /**
   * File a match's table hands as hand records once the match is complete: the deck each player
   * played, the opponent's deck, play or draw and the result from the match. Filing again
   * (the match is sent more than once) refreshes those and leaves the team's notes and tags.
   * A filed hand someone deleted stays deleted.
   */
  function fileTableHands(m: Match) {
    const rid = m.engine?.recordId;
    // Table hands are Phase's: only the game server files its matches, so a record made up under
    // another engine's name never releases a hand held for a game still being played.
    if (!rid || !m.complete || m.engine?.name !== 'phase-rs') return;
    const key = matchKey(rid);
    const a = m.aPlayer?.toLowerCase(), b = m.bPlayer?.toLowerCase();
    for (const t of store.all<TableHand>('tableHands')) {
      if (t.key !== key || !t.seen.length) continue;
      const who = t.player.toLowerCase();
      const seat = who === a && who !== b ? 'a' : who === b && who !== a ? 'b' : undefined;
      const g = m.games.find((x) => x.number === t.game);
      if (!seat || !g || t.game > 3) continue;
      const v = store.get<DeckVersion>('versions', seat === 'a' ? m.aVersionId : m.bVersionId ?? '');
      const oppVersion = store.get<DeckVersion>('versions', seat === 'a' ? m.bVersionId ?? '' : m.aVersionId);
      const oppDeck = store.get<Deck>('decks', oppVersion?.deckId ?? (seat === 'a' ? m.bDeckId ?? '' : ''));
      if (!v) continue;
      const pool = [...v.main, ...v.side];
      const fields = {
        deckId: v.deckId, versionId: v.id, opponent: oppDeck?.name ?? 'unknown', game: t.game as 1 | 2 | 3,
        side: (seat === 'a') === g.aOnPlay ? 'play' as const : 'draw' as const,
        won: g.winner === 'draw' ? undefined : g.winner === seat,
      };
      if (t.handId) {
        const h = store.get<Hand>('hands', t.handId);
        if (!h) continue;
        const next: Hand = { ...h, ...fields, updatedAt: now() };
        if (next.won === undefined) delete next.won;
        store.put('hands', next);
        continue;
      }
      const at = now();
      const h: Hand = {
        id: store.newId(), ...fields, mulligans: t.mulligans, seen: t.seen.map((s) => s.map((n) => listName(n, pool))),
        kept: true, bottom: t.bottom.map((n) => listName(n, pool)), source: 'game', note: t.note, tags: [],
        ...(t.later && !t.note ? { later: true } : {}), player: t.player, createdAt: at, updatedAt: at,
      };
      if (h.won === undefined) delete h.won;
      store.put('hands', h);
      store.put('tableHands', { ...t, handId: h.id, updatedAt: at });
    }
  }

  app.get('/api/auth/opening-hands', (c) => {
    const p = playerOf(c);
    if (!p) throw fail(401, 'Sign in required.');
    const key = c.req.query('key') ?? '';
    return c.json(store.all<TableHand>('tableHands').filter((t) => t.key === key && t.player === p.name).sort((x, y) => x.game - y.game).map(tableView));
  });

  /**
   * The table sends the hand once it is kept, and the note, Later or Dismiss whenever the player
   * acts. Each request sets only the fields it carries. Once filed, the note lives on the hand
   * record, and the cards stay as filed.
   *
   * A note may carry `noteBase`, the saved note it was written from (or a list of them, when the
   * table can't know which of its own saves lands first). When the saved note is none of them
   * (another tab, or the Hands tab, changed it), nothing is saved and the answer is 409 with the
   * saved row, so the table can keep both texts.
   */
  app.put('/api/auth/opening-hands', async (c) => {
    const p = playerOf(c);
    if (!p) throw fail(401, 'Sign in required.');
    const b = await body(c);
    if (typeof b.key !== 'string' || !KEY.test(b.key)) throw fail(400, 'key must be the game code and generation, e.g. ABCD-3.');
    if (!Number.isInteger(b.game) || b.game < 1 || b.game > 9) throw fail(400, 'game must be a game number.');
    let cards: Pick<TableHand, 'mulligans' | 'seen' | 'bottom'> | undefined;
    if (b.seen !== undefined) {
      if (!Array.isArray(b.seen) || !b.seen.length) throw fail(400, 'seen must list at least one seven.');
      const mulligans = Number(b.mulligans ?? 0);
      if (!Number.isInteger(mulligans) || mulligans < 0 || mulligans + b.seen.length - 1 > MAX_MULLIGANS) throw fail(400, `That is more than ${MAX_MULLIGANS} mulligans.`);
      const seen = b.seen.map(sevenOf);
      const bottom: string[] = Array.isArray(b.bottom) ? b.bottom.map((n: unknown) => String(n ?? '').trim()) : [];
      // One card per mulligan, fewer when the first mulligan was free.
      if (bottom.length > mulligans + seen.length - 1) throw fail(400, 'More cards on the bottom than mulligans taken.');
      if (overPool(bottom, seen.at(-1)!.map((name: string) => ({ name, qty: 1 }))).length) throw fail(400, 'The bottom cards must come from the kept hand.');
      cards = { mulligans, seen, bottom };
    }
    const note = b.note === undefined ? undefined : cleanNote(b.note);
    const flag = (v: unknown, what: string) => { if (v !== undefined && typeof v !== 'boolean') throw fail(400, `${what} must be true or false.`); return v as boolean | undefined; };
    const later = flag(b.later, 'later');
    const dismissed = flag(b.dismissed, 'dismissed');
    // One base, or a few when the table cannot know which of its saves landed first.
    const bases = b.noteBase === undefined ? undefined : Array.isArray(b.noteBase) ? b.noteBase : [b.noteBase];
    if (bases && (!bases.length || bases.length > 5 || !bases.every((x: unknown) => typeof x === 'string'))) throw fail(400, 'noteBase must be text, or a list of up to five.');
    const noteBase = note !== undefined && bases ? bases.map((x: string) => x.trim()) : undefined;
    const saved = store.transaction(() => {
      const existing = store.all<TableHand>('tableHands').find((t) => t.key === b.key && t.game === b.game && t.player === p.name);
      if (noteBase !== undefined) {
        const current = existing ? tableView(existing).note : '';
        if (!noteBase.includes(current)) return { conflict: existing ? tableView(existing) : undefined };
      }
      const at = now();
      const t: TableHand = existing ?? { id: store.newId(), key: b.key, game: b.game, player: p.name, mulligans: 0, seen: [], bottom: [], note: '', createdAt: at, updatedAt: at };
      if (cards && !t.handId) Object.assign(t, cards);
      if (note !== undefined) t.note = note;
      if (later !== undefined) { if (later) t.later = true; else delete t.later; }
      if (dismissed !== undefined) { if (dismissed) t.dismissed = true; else delete t.dismissed; }
      t.updatedAt = at;
      store.put('tableHands', t);
      const h = t.handId ? store.get<Hand>('hands', t.handId) : undefined;
      if (h && (note !== undefined || later !== undefined)) {
        if (note !== undefined) h.note = note;
        if (later) h.later = true;
        if (later === false || h.note) delete h.later;
        h.updatedAt = at;
        store.put('hands', h);
      }
      // Sent after the match was filed (a note written on the result screen): file it now.
      const m = store.all<Match>('matches').find((x) => x.source === 'engine' && x.engine?.name === 'phase-rs' && x.engine.recordId && matchKey(x.engine.recordId) === t.key);
      if (m) fileTableHands(m);
      return { row: store.get<TableHand>('tableHands', t.id)! };
    });
    if ('conflict' in saved) return c.json({ error: 'This note was changed somewhere else.', hand: saved.conflict ?? null }, 409);
    return c.json(tableView(saved.row));
  });

  return { fileTableHands };
}
