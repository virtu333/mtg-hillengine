/**
 * Scheduled database backups: a copy of the SQLite database (VACUUM INTO) in `dir` when the
 * server starts and then every `hours`, keeping the newest `keep`. A copy is written under a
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

/** Back up now and on a timer. Returns a function that stops the timer. */
export function startBackups(store: Store, opts: BackupOptions): () => void {
  const run = () => {
    try { console.log(`Database backup: ${path.basename(backupNow(store, opts.dir, opts.keep))}`); } catch (e) { console.error('Database backup failed:', e); }
  };
  run();
  const timer = setInterval(run, opts.hours * 3600_000);
  timer.unref();
  return () => clearInterval(timer);
}
