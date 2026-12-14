/**
 * Format backfill for the workspace database: matches and simulated studies stored before they
 * carried a format get the format their decks agree on. See server/formats.ts.
 *
 *   npm run formats                     dry run: what would be written, what needs review, Standard reconciliation
 *   npm run formats -- --apply          snapshot the database next to it, write, then check again
 *   npm run formats -- [--apply] FILE   another database file (default DATA_DIR/workspace.sqlite)
 *
 * Exits 1 when the Standard reconciliation finds a difference or records need review.
 */
import path from 'node:path';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Store } from '../server/store.ts';
import { applyFormatBackfill, planFormatBackfill, reconcileStandard, type FormatPlan, type Reconciliation } from '../server/formats.ts';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const apply = args.includes('--apply');
const file = args.find((a) => !a.startsWith('--')) ?? path.join(process.env.DATA_DIR ?? path.join(root, 'data'), 'workspace.sqlite');
if (!existsSync(file)) { console.error(`No database at ${file}.`); process.exit(2); }
const store = new Store(file);

const show = (label: string, plan: FormatPlan, rec: Reconciliation) => {
  console.log(`\n${label}`);
  console.log(`  Matches: ${plan.matches.total} (format stored on ${plan.matches.stored}, to write ${plan.matches.toWrite.length}, to review ${plan.matches.review.length})`);
  console.log(`  By format: ${Object.entries(plan.byFormat).map(([f, n]) => `${f} ${n}`).join(', ') || 'none'}`);
  console.log(`  Simulated studies: ${plan.studies.total} (stored ${plan.studies.stored}, to write ${plan.studies.toWrite.length}, to review ${plan.studies.review.length})`);
  console.log(`  Day sessions: to write ${plan.sessions.toWrite.length}, to review ${plan.sessions.review.length}`);
  for (const r of [...plan.matches.review, ...plan.studies.review, ...plan.sessions.review]) console.log(`  Review ${r.id}: ${r.reason}`);
  for (const s of plan.mixedSessions) console.log(`  Session "${s.title}" ${s.date} holds ${s.formats.join(' and ')} matches (${s.id})`);
  console.log(`  Standard reconciliation: ${rec.ok ? 'no differences' : 'DIFFERENCES'} over ${rec.grids} grids (${rec.counted.before} pooled match results vs ${rec.counted.standard} Standard), ${rec.simGrids} simulated grids and ${rec.outsideGrids} outside grids`);
  for (const d of rec.differences) console.log(`  ${d}`);
};

show(apply ? 'Before' : 'Dry run (nothing written)', planFormatBackfill(store), reconcileStandard(store));
if (apply) {
  const snapshot = `${file}.before-formats-${new Date().toISOString().replace(/[:.]/g, '-')}`;
  store.backup(snapshot);
  console.log(`\nSnapshot: ${snapshot}`);
  const done = applyFormatBackfill(store);
  console.log(`Wrote ${done.matches.toWrite.length} match formats, ${done.studies.toWrite.length} study formats and ${done.sessions.toWrite.length} day session formats.`);
}
const after = planFormatBackfill(store), rec = reconcileStandard(store);
if (apply) show('After', after, rec);
store.close();
process.exit(rec.ok && !after.matches.review.length && !after.studies.review.length && !after.sessions.review.length ? 0 : 1);
