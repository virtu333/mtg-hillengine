import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { backupIfDue, backupNow } from '../server/backups.ts';
import { Store } from '../server/store.ts';

/*
 * Adversarial review 2026-12-18, saved data. SD-09: the database is copied at every server start
 * and the newest 14 copies are kept. Every deploy is a start, so a day with 14 deploys (or a
 * crash loop of a few minutes) leaves no copy older than that day: the "bad write or mistake"
 * the copies are for can no longer be undone once it is a day old.
 */
describe('SD-09: database copies and server restarts', () => {
  let dir: string;
  afterEach(() => rmSync(dir, { recursive: true, force: true }));

  it('a copy from last week is still there after a day of restarts', () => {
    dir = mkdtempSync(path.join(tmpdir(), 'sd-backups-'));
    const store = new Store(':memory:');
    const KEEP = 14; // server/index.ts: BACKUP_KEEP default
    // One copy a day for a week (the 24 h timer of a server that stayed up).
    for (let day = 1; day <= 7; day++) backupNow(store, dir, KEEP, new Date(Date.UTC(2026, 11, day, 6, 0, 0)));
    // The 8th: fifteen starts in one afternoon (deploys, or a crash loop), each asking for its start-up copy.
    for (let n = 0; n < 15; n++) backupIfDue(store, dir, KEEP, 24, new Date(Date.UTC(2026, 11, 8, 13, n * 4, 0)));
    const days = [...new Set(readdirSync(dir).filter((f) => f.endsWith('.sqlite')).map((f) => f.slice('workspace-'.length, 'workspace-2026-12-08'.length)))].sort();
    // Correct: copies still reach back before the day of the restarts.
    expect(days.length, `copies left are from: ${days.join(', ')}`).toBeGreaterThan(1);
  });
});
