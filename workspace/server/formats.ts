/**
 * Format backfill and the Standard reconciliation.
 *
 * Matches and simulated studies stored before they carried a format get one written down: the
 * format their decks agree on. Readers already infer the same thing (resolveFormats), so the
 * backfill changes no number anywhere; it only makes the format a stored fact. A record whose
 * decks disagree, or whose deck is missing, is listed for review and left alone.
 *
 * The reconciliation compares every matchup grid the workspace shows as it was computed before
 * formats (all matches pooled) with the Standard grid now. Until other formats have matches,
 * the two must be identical; any difference is listed.
 *
 * Run with `npm run formats` (dry run) or `npm run formats -- --apply` (snapshot, then write),
 * or as an admin through GET /api/admin/formats and POST /api/admin/formats/backfill.
 */
import { buildMatrix, inferFormat, isDaySession, resolveFormats, type Matrix } from '../shared/analytics.ts';
import type { Deck, DeckVersion, Match, Session, SessionMode } from '../shared/model.ts';
import { buildSimMatrix, type SimStudy } from '../shared/sim.ts';
import { buildOutsideMatrix, type OutsideStudy } from '../shared/outside.ts';
import type { Store } from './store.ts';

export interface FormatPlan {
  matches: { total: number; stored: number; toWrite: { id: string; format: string }[]; review: { id: string; reason: string }[] };
  studies: { total: number; stored: number; toWrite: { id: string; format: string }[]; review: { id: string; reason: string }[] };
  /** Day sessions the workspace made (team games, engine games, ladder): each holds one format. Older ones are Standard's. */
  sessions: { toWrite: { id: string; format: string }[]; review: { id: string; reason: string }[] };
  /** Matches per format once every inferable format is written. */
  byFormat: Record<string, number>;
  /** Sessions holding matches of more than one format. Each match keeps its own; listed so someone can split them. */
  mixedSessions: { id: string; title: string; date: string; formats: string[] }[];
}

export function planFormatBackfill(store: Store): FormatPlan {
  const versions = new Map(store.all<DeckVersion>('versions').map((v) => [v.id, v]));
  const decks = new Map(store.all<Deck>('decks').map((d) => [d.id, d]));
  const matches = store.all<Match>('matches');
  const plan: FormatPlan = {
    matches: { total: matches.length, stored: 0, toWrite: [], review: [] },
    studies: { total: 0, stored: 0, toWrite: [], review: [] },
    sessions: { toWrite: [], review: [] },
    byFormat: {},
    mixedSessions: [],
  };
  const sessionFormats = new Map<string, Set<string>>();
  for (const m of matches) {
    let format = m.format;
    if (format) plan.matches.stored++;
    else {
      const got = inferFormat(m, versions, decks);
      if (got.format) plan.matches.toWrite.push({ id: m.id, format: (format = got.format) });
      else plan.matches.review.push({ id: m.id, reason: got.reason! });
    }
    if (!format) continue;
    plan.byFormat[format] = (plan.byFormat[format] ?? 0) + 1;
    const set = sessionFormats.get(m.sessionId) ?? new Set();
    set.add(format);
    sessionFormats.set(m.sessionId, set);
  }
  for (const s of store.all<Session>('sessions')) {
    if (s.format || !isDaySession(s)) continue;
    const fs = [...(sessionFormats.get(s.id) ?? [])];
    if (fs.every((f) => f === 'standard')) plan.sessions.toWrite.push({ id: s.id, format: 'standard' });
    else plan.sessions.review.push({ id: s.id, reason: `A day session from before formats holds ${fs.sort().join(' and ')} matches.` });
  }
  for (const [id, set] of sessionFormats) {
    if (set.size < 2) continue;
    const s = store.get<Session>('sessions', id);
    plan.mixedSessions.push({ id, title: s?.title ?? '?', date: s?.date ?? '?', formats: [...set].sort() });
  }
  const studies = store.all<SimStudy>('simStudies');
  plan.studies.total = studies.length;
  for (const s of studies) {
    if (s.format) { plan.studies.stored++; continue; }
    const fa = decks.get(versions.get(s.aVersionId)?.deckId ?? '')?.format, fb = decks.get(versions.get(s.bVersionId)?.deckId ?? '')?.format;
    if (fa && fa === fb) plan.studies.toWrite.push({ id: s.id, format: fa });
    else plan.studies.review.push({ id: s.id, reason: !fa || !fb ? "A deck version isn't in the registry." : `The decks are from different formats: ${fa} and ${fb}.` });
  }
  return plan;
}

/** Write the formats the plan found. Running it again writes nothing. */
export function applyFormatBackfill(store: Store): FormatPlan {
  return store.transaction(() => {
    const plan = planFormatBackfill(store);
    for (const { id, format } of plan.matches.toWrite) {
      const m = store.get<Match>('matches', id);
      if (m && !m.format) store.put('matches', { ...m, format });
    }
    for (const { id, format } of plan.sessions.toWrite) {
      const s = store.get<Session>('sessions', id);
      if (s && !s.format) store.put('sessions', { ...s, format });
    }
    for (const { id, format } of plan.studies.toWrite) {
      const s = store.get<SimStudy>('simStudies', id);
      if (s && !s.format) store.put('simStudies', { ...s, format });
    }
    return plan;
  });
}

/** Every source the Matchups page offers, with and without older versions. */
const GRIDS: { modes: SessionMode[]; currentOnly: boolean }[] = [
  ['counted'], ['controlled'], ['ladder'], ['tournament'], ['rehearsal'], ['exploration'], ['counted', 'controlled', 'ladder', 'tournament', 'rehearsal'],
].flatMap((modes) => [true, false].map((currentOnly) => ({ modes: modes as SessionMode[], currentOnly })));

export interface Reconciliation {
  ok: boolean;
  grids: number;
  /** Complete matches each pooled grid counted, summed over grids, before and now. */
  counted: { before: number; standard: number };
  simGrids: number;
  outsideGrids: number;
  differences: string[];
}

const cellKey = (m: Matrix) => JSON.stringify({
  // A row of a deck from another format with no results didn't exist as Standard data: skip it.
  rows: m.rows.filter((r) => r.deck.format === 'standard' || Object.keys(r.cells).length).map((r) => ({ deck: r.deck.id, field: r.field ?? null, cells: Object.keys(r.cells).sort().map((k) => [k, r.cells[k]]) })),
  columns: m.columns.map((c) => c.id),
});

/** Compare the grids as computed before formats (everything pooled) with the Standard grids now. */
export function reconcileStandard(store: Store): Reconciliation {
  const decks = store.all<Deck>('decks'), versions = store.all<DeckVersion>('versions'), sessions = store.all<Session>('sessions');
  const raw = store.all<Match>('matches');
  const resolved = resolveFormats(raw, versions, decks);
  const out: Reconciliation = { ok: true, grids: 0, counted: { before: 0, standard: 0 }, simGrids: 0, outsideGrids: 0, differences: [] };
  const played = (m: Matrix) => m.rows.reduce((n, r) => n + Object.values(r.cells).reduce((k, c) => k + c.matches.w + c.matches.l + c.matches.d, 0), 0);
  for (const g of GRIDS) {
    const before = buildMatrix(decks, versions, sessions, raw, g);
    const now = buildMatrix(decks, versions, sessions, resolved, { ...g, format: 'standard' });
    out.grids++;
    out.counted.before += played(before);
    out.counted.standard += played(now);
    if (cellKey(before) !== cellKey(now)) out.differences.push(`Grid ${g.modes.join('+')}${g.currentOnly ? '' : ' (all versions)'} differs.`);
  }
  const studies = store.all<SimStudy>('simStudies');
  // Before formats, every study was in the one grid: "before" treats every deck and study as Standard.
  const asBefore = { decks: decks.map((d) => ({ ...d, format: 'standard' })), studies: studies.map((s) => ({ ...s, format: 'standard' })) };
  const pooled = buildSimMatrix(asBefore.decks, versions, asBefore.studies, undefined, 'standard');
  if (pooled.pilot !== buildSimMatrix(decks, versions, studies, undefined, 'standard').pilot) out.differences.push('The simulated grid opens on a different pilot.');
  for (const pilot of pooled.pilots) {
    out.simGrids++;
    const before = buildSimMatrix(asBefore.decks, versions, asBefore.studies, pilot, 'standard');
    const now = buildSimMatrix(decks, versions, studies, pilot, 'standard');
    const key = (m: typeof now) => JSON.stringify(m.rows.map((r) => [r.deck.id, Object.keys(r.cells).sort().map((k) => [k, r.cells[k].study.id, r.cells[k].games, r.cells[k].winRate, r.cells[k].matches ?? null])]));
    if (key(before) !== key(now)) out.differences.push(`Simulated grid for ${pilot} differs.`);
  }
  // Outside reports name decks; before formats every deck was a candidate for a name.
  const outside = store.all<OutsideStudy>('outsideStudies');
  for (const o of outside) {
    out.outsideGrids++;
    const before = buildOutsideMatrix(asBefore.decks, outside.map((x) => ({ ...x, format: 'standard' })), o.id, 'standard');
    const now = buildOutsideMatrix(decks, outside, o.id, 'standard');
    const key = (m: typeof now) => JSON.stringify(m.rows.map((r) => [r.deck.id, r.cells, r.overall ?? null, r.field ?? null]));
    if (key(before) !== key(now)) out.differences.push(`Outside grid ${o.id} differs.`);
  }
  out.ok = !out.differences.length;
  return out;
}
