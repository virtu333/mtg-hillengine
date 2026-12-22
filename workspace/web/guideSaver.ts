/**
 * Saves a guide's matchups one request at a time and keeps what is not saved yet.
 *
 * One saver lives per guide for as long as the page does, so a change that could not be sent
 * (a deploy, a lost connection) is kept and tried again even after the editor is closed.
 * Each save says what the matchup was before, and the server refuses one that a teammate has
 * changed since. Waiting for each answer keeps the editor from clashing with its own last save.
 */
import type { GuideBranch } from '../shared/guide.ts';
import { ApiError, isTransient } from './api.ts';

/** What the server answers a save with. */
export interface GuideSaved { updatedAt: string; compiled?: unknown }
/** A teammate changed a matchup this editor was changing: theirs, and ours that was refused. */
export interface Clash { id: string; message: string; mine: GuideBranch | null; theirs: GuideBranch | null }
export type SendGuide<S> = (body: Record<string, unknown>) => Promise<S>;

const same = (a: GuideBranch | null | undefined, b: GuideBranch | null | undefined): boolean => {
  if (!a || !b) return !a && !b;
  const key = (x: GuideBranch) => JSON.stringify([x.id, x.opponent, x.side, x.condition?.trim() ? x.condition : '', x.ins.map((e) => [e.name, e.qty]), x.outs.map((e) => [e.name, e.qty]), x.note ?? '']);
  return key(a) === key(b);
};

export class GuideSaver<S extends GuideSaved = GuideSaved> {
  /** Each matchup as the server last had it: what a save says it is changing. */
  private bases = new Map<string, GuideBranch>();
  /** Matchups changed here and not saved yet; null = removed. */
  private pending = new Map<string, GuideBranch | null>();
  /** Changes sent whose answer never came: the server may or may not have them. */
  private unanswered = new Map<string, (GuideBranch | null)[]>();
  private clashes = new Map<string, Clash>();
  private running: Promise<void> | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private tries = 0;
  /** Why the last save did not go through, and whether it is being tried again. */
  problem: { message: string; retrying: boolean } | null = null;
  /** The open editor. */
  onSaved: (g: S) => void = () => {};
  onState: () => void = () => {};

  constructor(private send: SendGuide<S>, private retryWait: (attempt: number) => number = (n) => Math.min(15_000, 2_000 * 2 ** n)) {}

  get clash(): Clash | null { return this.clashes.values().next().value ?? null; }
  /** Something typed here is not on the server. */
  get dirty(): boolean { return this.pending.size > 0 || this.clashes.size > 0 || !!this.running; }

  /** The guide as just read from the server. Returns its matchups with the unsaved changes shown on top. */
  loaded(branches: GuideBranch[]): GuideBranch[] {
    const mine = new Map<string, GuideBranch | null>([...[...this.clashes].map(([id, c]) => [id, c.mine] as const), ...this.pending]);
    // An unsaved matchup keeps the base it was written from, so a teammate's change still shows as one.
    const bases = new Map(branches.map((b) => [b.id, b]));
    for (const id of mine.keys()) { const b = this.bases.get(id); if (b) bases.set(id, b); else bases.delete(id); }
    this.bases = bases;
    const out = branches.flatMap((b) => (mine.has(b.id) ? (mine.get(b.id) ? [mine.get(b.id)!] : []) : [b]));
    for (const [id, b] of mine) if (b && !branches.some((x) => x.id === id)) out.push(b);
    return out;
  }

  /** A matchup changed (null = removed). Sent after a short pause in typing. */
  change(id: string, branch: GuideBranch | null) {
    const clash = this.clashes.get(id);
    // Until the clash is settled there is nothing to send: keep the newest text in it.
    if (clash) { this.clashes.set(id, { ...clash, mine: branch }); this.onState(); return; }
    this.pending.set(id, branch);
    this.later(400);
  }

  private later(ms: number) {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => { void this.flush(); }, ms);
  }

  /** Send everything not saved yet. True when nothing is left unsaved. */
  async flush(): Promise<boolean> {
    clearTimeout(this.timer);
    // A change made while the last run was finishing gets a run of its own.
    while (this.running) await this.running;
    if (this.pending.size) {
      this.running = this.run().finally(() => { this.running = null; });
      await this.running;
      this.onState();
    }
    return !this.dirty;
  }

  private async run() {
    const refused = new Map<string, GuideBranch | null>();
    let problem: GuideSaver['problem'] = null;
    while (this.pending.size) {
      const [id, branch] = this.pending.entries().next().value!;
      this.pending.delete(id);
      const base = this.bases.get(id) ?? null;
      try {
        const g = await this.send(branch ? { branch, base } : { removeBranch: id, base });
        this.settled(id, branch);
        this.tries = 0;
        this.onSaved(g);
      } catch (e) {
        const body = e instanceof ApiError ? (e.body as { conflict?: boolean; branch?: GuideBranch | null } | undefined) : undefined;
        if (body?.conflict) {
          const theirs = body.branch ?? null;
          // The newest text: typed while this save was out, or what was refused.
          const mine = this.pending.has(id) ? this.pending.get(id)! : branch;
          this.pending.delete(id);
          const ours = this.unanswered.get(id)?.some((b) => same(b, theirs));
          this.settled(id, theirs);
          // "Their" version is one of our own saves whose answer was lost: carry on from it.
          if (ours) { if (!same(mine, theirs)) this.pending.set(id, mine); } else this.clashes.set(id, { id, message: (e as Error).message, mine, theirs });
          continue;
        }
        const retrying = isTransient(e);
        problem = { message: (e as Error).message, retrying };
        if (retrying) this.unanswered.set(id, [...(this.unanswered.get(id) ?? []), branch]);
        if (!this.pending.has(id)) refused.set(id, branch);
        // No answer: the rest would fail too. A refusal is about this matchup only.
        if (retrying) break;
      }
    }
    for (const [id, b] of refused) if (!this.pending.has(id)) this.pending.set(id, b);
    this.problem = problem;
    if (problem?.retrying) this.later(this.retryWait(this.tries++));
  }

  private settled(id: string, branch: GuideBranch | null) {
    if (branch) this.bases.set(id, branch); else this.bases.delete(id);
    this.unanswered.delete(id);
  }

  /** Settle the clash shown: take theirs, or send ours over it. */
  settle(keepMine: boolean): Promise<boolean> {
    const c = this.clash;
    if (!c) return Promise.resolve(!this.dirty);
    this.clashes.delete(c.id);
    if (keepMine) this.pending.set(c.id, c.mine);
    this.onState();
    return this.flush();
  }
}
