/**
 * Scheduled database backups: a copy of the SQLite database (VACUUM INTO) in `dir` every `hours`
 * (at start too, when the newest copy is older than that), keeping the newest `keep`. A copy is written under a
 * temp name and renamed, so a file named workspace-*.sqlite is always complete.
 *
 * They sit on the same volume as the database, so they guard against bad writes and mistakes,
 * not a lost volume: download one now and then (GET /api/admin/backup, admins).
 */
import { mkdirSync, readdirSync, renameSync, rmSync } from 'node:fs';
import path from 'node:path';
import type { Store } from './store.ts';

export interface BackupOptions { dir: string; hours: number; keep: number }

const NAME = /^workspace-\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}Z\.sqlite$/;

/** Make one backup now and drop the oldest beyond `keep`. Returns the new file's path. */
export function backupNow(store: Store, dir: string, keep: number, at = new Date()): string {
  mkdirSync(dir, { recursive: true });
  const name = `workspace-${at.toISOString().slice(0, 19).replace(/:/g, '-')}Z.sqlite`;
  const file = path.join(dir, name);
  const tmp = `${file}.tmp`;
  rmSync(tmp, { force: true });
  try {
    store.backup(tmp);
    renameSync(tmp, file);
  } catch (e) {
    rmSync(tmp, { force: true });
    throw e;
  }
  const all = readdirSync(dir).filter((f) => NAME.test(f)).sort();
  for (const old of all.slice(0, Math.max(0, all.length - keep))) rmSync(path.join(dir, old), { force: true });
  // Leftovers from a copy cut off by a restart.
  for (const f of readdirSync(dir)) if (f.endsWith('.sqlite.tmp') && f !== path.basename(tmp)) rmSync(path.join(dir, f), { force: true });
  return file;
}

/** When the newest complete backup in `dir` was made, from its name. */
export function newestBackupAt(dir: string): number | undefined {
  let names: string[];
  try { names = readdirSync(dir).filter((f) => NAME.test(f)).sort(); } catch { return undefined; }
  const last = names.at(-1);
  if (!last) return undefined;
  const at = Date.parse(last.slice('workspace-'.length, -'Z.sqlite'.length).replace(/T(\d{2})-(\d{2})-(\d{2})$/, 'T$1:$2:$3') + 'Z');
  return Number.isNaN(at) ? undefined : at;
}

/**
 * Make a backup if the newest one is at least `hours` old (or there is none). A server start
 * calls this: a day of restarts (deploys, a crash loop) then makes one copy, not one per start,
 * and doesn't push every older copy out of the `keep` that are kept.
 */
export function backupIfDue(store: Store, dir: string, keep: number, hours: number, at = new Date()): string | undefined {
  const newest = newestBackupAt(dir);
  if (newest !== undefined && at.getTime() - newest < hours * 3600_000) return undefined;
  return backupNow(store, dir, keep, at);
}

/**
 * Back up when one is due and then every `hours`, counted from the newest copy so restarts don't
 * put the next one off. Returns a function that stops the timer.
 */
export function startBackups(store: Store, opts: BackupOptions): () => void {
  const every = opts.hours * 3600_000;
  const run = () => {
    try { console.log(`Database backup: ${path.basename(backupNow(store, opts.dir, opts.keep))}`); } catch (e) { console.error('Database backup failed:', e); }
  };
  let timer: NodeJS.Timeout | undefined;
  const newest = newestBackupAt(opts.dir);
  const wait = newest === undefined ? 0 : Math.max(0, newest + every - Date.now());
  if (wait === 0) run();
  else console.log(`Database backup: the newest copy is ${Math.round((Date.now() - newest!) / 60_000)} min old; next in ${Math.round(wait / 60_000)} min`);
  const first = setTimeout(() => {
    run();
    timer = setInterval(run, every);
    timer.unref();
  }, wait > 0 ? wait : every);
  first.unref();
  return () => { clearTimeout(first); clearInterval(timer); };
}
