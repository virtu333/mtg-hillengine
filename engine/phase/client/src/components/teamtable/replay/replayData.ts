/**
 * (mtg-hillengine) Data for the replay viewer: what the workspace serves for
 * one view of a recorded match, and the pure helpers the page steps with.
 *
 * The game server replays the match's decision log once per view
 * (`server-core/src/replay_view.rs`): one step per recorded action, plus a
 * step where each game starts or picks up after a takeback. Boards come as
 * patches: the first is the whole board, each later one only what changed
 * since the last board sent, and a step replay could not reproduce has none.
 */
import type { GameState } from "../../../adapter/types.ts";

/** The three views: seat A at the bottom with both hands face up, or one seat's own view. */
export type ReplayViewName = "both" | "0" | "1";

export interface ReplayStep {
  kind: "start" | "act";
  /**
   * The action's ordinal in the log (what blind review anchors on). Absent on a start step and
   * on a match concession (the match's last step).
   */
  ordinal?: number;
  line?: number;
  actor?: 0 | 1;
  game: number;
  turn: number;
  /** Whose turn it is on this step's board. */
  active?: 0 | 1;
  /** What the actor was asked (`Priority`, `DeclareBlockers`, ...). */
  prompt?: string;
  /** The public log text. Seats are written P1 and P2. */
  label: string;
  /** A priority pass that moved nothing. Other decisions without a log line are not quiet. */
  quiet?: boolean;
  /** False when replay lost track here: no board. */
  verified: boolean;
  takenBack?: boolean;
  /** How long the actor looked at the position. */
  ms?: number;
  life?: number[];
}

/** One patch operation: `[path, value]` sets, `[path]` deletes. An empty path is the whole board. */
export type PatchOp = [Array<string | number>, unknown?];

export interface ReplayPayload {
  v: number;
  build: unknown;
  seat: number;
  hands: "seat" | "both";
  steps: ReplayStep[];
  frames: Array<PatchOp[] | null>;
}

export interface ReplayMeta {
  recordId: string;
  matchId: string;
  sessionId: string;
  players: [string, string];
  games: Array<{ number: number; winner: "a" | "b" | "draw" | null }>;
  view: ReplayViewName;
  /** Who may watch: the whole team, or only the two players (and admins). */
  access: "team" | "players";
}

export interface ReplayResponse {
  meta: ReplayMeta;
  replay: ReplayPayload;
}

type Container = Record<string | number, unknown>;

/** A shallow copy of an object or array. */
const copy = (node: unknown): Container =>
  (Array.isArray(node) ? [...node] : { ...(node as Container) }) as Container;

/**
 * Apply one patch to `doc` without changing it: every container on an
 * operation's path is copied, the rest is shared with `doc`.
 */
export function applyPatch<T>(doc: T, ops: PatchOp[]): T {
  let root: unknown = doc;
  for (const [path, ...rest] of ops) {
    if (path.length === 0) {
      root = rest[0];
      continue;
    }
    const top = copy(root);
    let parent = top;
    for (const key of path.slice(0, -1)) {
      const next = copy(parent[key]);
      parent[key] = next;
      parent = next;
    }
    const last = path[path.length - 1];
    if (rest.length > 0) parent[last] = rest[0];
    else if (Array.isArray(parent)) parent.splice(Number(last), 1);
    else delete parent[last];
    root = top;
  }
  return root as T;
}

/**
 * Every step's board. A step without a board (replay lost track) shows the
 * last board there was; `null` only before the first board.
 */
export function buildBoards(frames: ReplayPayload["frames"]): Array<GameState | null> {
  const boards: Array<GameState | null> = [];
  let last: GameState | null = null;
  for (const ops of frames) {
    if (ops) last = applyPatch(last, ops) as GameState;
    boards.push(last);
  }
  return boards;
}

/** A step's text with seat labels turned into the players' names. */
export function withNames(label: string, players: readonly [string, string]): string {
  return label.replace(/\bP([12])\b/g, (_, n: string) => players[Number(n) - 1]);
}

/**
 * Steps the controls stop on: every step that changed something someone could
 * see. Quiet passes are folded unless asked for.
 */
export function stopsOf(steps: readonly ReplayStep[], showPasses: boolean): number[] {
  const out: number[] = [];
  steps.forEach((s, i) => {
    if (showPasses || !s.quiet || !s.verified) out.push(i);
  });
  return out;
}

/** The next or previous stop from `index`; stays put at either end. */
export function stepFrom(stops: readonly number[], index: number, dir: 1 | -1): number {
  if (dir === 1) return stops.find((s) => s > index) ?? index;
  for (let i = stops.length - 1; i >= 0; i--) if (stops[i] < index) return stops[i];
  return index;
}

/** A turn of one game, in step order. */
export interface TurnSpan {
  game: number;
  turn: number;
  active: 0 | 1 | undefined;
  first: number;
  last: number;
}

/** The turns the steps fall into, game by game. */
export function turnsOf(steps: readonly ReplayStep[]): TurnSpan[] {
  const spans: TurnSpan[] = [];
  steps.forEach((s, i) => {
    const cur = spans[spans.length - 1];
    if (cur && cur.game === s.game && cur.turn === s.turn) {
      cur.last = i;
      if (cur.active === undefined) cur.active = s.active;
    } else {
      spans.push({ game: s.game, turn: s.turn, active: s.active, first: i, last: i });
    }
  });
  return spans;
}

/**
 * The stop that starts the next turn, or (going back) the start of this turn,
 * or of the turn before when already there. Turns with no stop are skipped.
 */
export function turnStop(stops: readonly number[], spans: readonly TurnSpan[], index: number, dir: 1 | -1): number {
  const at = spans.findIndex((t) => index >= t.first && index <= t.last);
  if (at < 0) return index;
  const firstStopIn = (t: TurnSpan) => stops.find((s) => s >= t.first && s <= t.last);
  if (dir === 1) {
    for (let j = at + 1; j < spans.length; j++) {
      const s = firstStopIn(spans[j]);
      if (s !== undefined) return s;
    }
    return index;
  }
  for (let j = at; j >= 0; j--) {
    const s = firstStopIn(spans[j]);
    if (s !== undefined && s < index) return s;
  }
  return index;
}

/** "4s", "1m 20s"; nothing under a second. */
export function thinkTime(ms: number | undefined): string {
  if (!ms || ms < 1000) return "";
  const s = Math.round(ms / 1000);
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
}

/**
 * Where a step sits among the log's decisions: the last decision at or before it, and how many
 * steps without one (a game's start, a match concession) follow that decision up to it.
 */
export interface StepPlace {
  /** -1 before the first decision. */
  ordinal: number;
  after: number;
}

export function placeOf(steps: readonly ReplayStep[], index: number): StepPlace {
  let i = Math.min(index, steps.length - 1);
  let after = 0;
  while (i >= 0 && steps[i].ordinal === undefined) {
    i -= 1;
    after += 1;
  }
  return { ordinal: i >= 0 ? (steps[i].ordinal as number) : -1, after };
}

/**
 * The same place in another view's steps. A player's own view leaves out the other player's
 * plays they weren't shown, so a decision missing there lands on the last step before it.
 */
export function indexOfPlace(steps: readonly ReplayStep[], place: StepPlace): number {
  let at = -1;
  steps.forEach((s, i) => {
    if (s.ordinal !== undefined && s.ordinal <= place.ordinal) at = i;
  });
  const exact = place.ordinal < 0 || (at >= 0 && steps[at].ordinal === place.ordinal);
  if (exact) {
    for (let k = 0; k < place.after; k++) {
      const n = at + 1;
      if (n >= steps.length || steps[n].ordinal !== undefined) break;
      at = n;
    }
  }
  return Math.max(0, at);
}

/** The step for a log ordinal, else the nearest step before where it would be. */
export function stepOfOrdinal(steps: readonly ReplayStep[], ordinal: number): number {
  let best = 0;
  steps.forEach((s, i) => {
    if (s.ordinal !== undefined && s.ordinal <= ordinal) best = i;
  });
  return best;
}
