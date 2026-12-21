/** JSON document store on SQLite (node:sqlite). One table, one row per record. */
import { DatabaseSync } from 'node:sqlite';
import { randomUUID } from 'node:crypto';

export type Collection = 'players' | 'decks' | 'versions' | 'sessions' | 'matches' | 'questions' | 'guides' | 'guideHistory' | 'packets' | 'log' | 'simStudies' | 'voice' | 'seeds' | 'authSessions' | 'passwordResets' | 'invites' | 'decisionLogs' | 'playIntents' | 'reviews' | 'reviewAnswers' | 'reviewScans' | 'outsideStudies' | 'gameNotes' | 'tableReports' | 'openGames' | 'pins' | 'metaRefreshes' | 'events' | 'qualifications' | 'eventReads' | 'settings' | 'metaNames' | 'metaNumbers' | 'hands' | 'handNotes' | 'tableHands' | 'notesKeys';

export class Store {
  private db: DatabaseSync;
  /** The database file, or ":memory:". */
  readonly file: string;
  constructor(file: string) {
    this.file = file;
    this.db = new DatabaseSync(file);
    this.db.exec(`
      PRAGMA journal_mode = WAL;
      -- Wait for another connection's write (a maintenance script, a backup) instead of failing at once.
      PRAGMA busy_timeout = 5000;
      CREATE TABLE IF NOT EXISTS docs (
        collection TEXT NOT NULL,
        id TEXT NOT NULL,
        data TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (collection, id)
      );
    `);
  }
  all<T>(c: Collection): T[] {
    return (this.db.prepare('SELECT data FROM docs WHERE collection = ? ORDER BY rowid').all(c) as { data: string }[]).map((r) => JSON.parse(r.data));
  }
  get<T>(c: Collection, id: string): T | undefined {
    const r = this.db.prepare('SELECT data FROM docs WHERE collection = ? AND id = ?').get(c, id) as { data: string } | undefined;
    return r ? JSON.parse(r.data) : undefined;
  }
  put<T extends { id: string }>(c: Collection, doc: T): T {
    this.db.prepare('INSERT INTO docs (collection, id, data, updated_at) VALUES (?, ?, ?, ?) ON CONFLICT(collection, id) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at')
      .run(c, doc.id, JSON.stringify(doc), new Date().toISOString());
    return doc;
  }
  delete(c: Collection, id: string): boolean {
    return Number(this.db.prepare('DELETE FROM docs WHERE collection = ? AND id = ?').run(c, id).changes) > 0;
  }
  transaction<T>(fn: () => T): T {
    this.db.exec('BEGIN');
    try { const out = fn(); this.db.exec('COMMIT'); return out; } catch (e) { this.db.exec('ROLLBACK'); throw e; }
  }
  /** Copy the whole database to a new file (SQLite VACUUM INTO). The file must not exist. */
  backup(file: string) { this.db.prepare('VACUUM INTO ?').run(file); }
  newId(): string { return randomUUID(); }
  close() { this.db.close(); }
}
