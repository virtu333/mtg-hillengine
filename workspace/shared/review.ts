/**
 * Blind decision review. A curator picks one decision from a recorded engine match; a teammate
 * sees only that seat's view of the position, commits a line, and only then sees what was played.
 * The engine (phase-server /review/*) builds the seat view; these are its shapes.
 */

export interface CardView { r: string; name?: string }
export interface PermanentView {
  r: string; name?: string; types: string[];
  tapped?: boolean; power?: number; toughness?: number; loyalty?: number;
  counters?: Record<string, number>; damage?: number; attached_to?: string;
  token?: boolean; face_down?: boolean; sick?: boolean; attacking?: boolean; blocking?: string[];
}
export interface SideView {
  life: number; poison?: number; library: number; hand_count: number;
  hand: CardView[]; graveyard: CardView[]; exile: CardView[]; battlefield: PermanentView[];
  mana?: Record<string, number>;
}
export interface StackView { r: string; name?: string; kind: 'spell' | 'ability' | 'trigger'; yours: boolean; targets?: string[] }
export interface SeatView {
  game: number; turn: number; phase: string; your_turn: boolean; decision: string;
  you: SideView; opponent: SideView; stack: StackView[];
}
export interface HistoryLine { turn: number; phase: string; text: string }
/**
 * The plays a reviewer picks from, as the engine offered them to the seat. Two answers are the
 * same play when their keys are equal. Attack keys are `attack:` plus `attacker>target` pairs
 * (target `opponent` or a planeswalker's or battle's ref); block keys are `block:` plus
 * `blocker>attacker` pairs; both in the listed order, joined by commas. When some pairs that are
 * each allowed aren't allowed together (menace needs two or more blockers, CR 702.111b), the
 * engine lists every legal whole declaration in `declarations`; otherwise any combination is legal.
 */
export type ReviewChoices =
  | { kind: 'plays'; plays: { key: string; label: string }[] }
  | { kind: 'attack'; attackers: { r: string; targets: string[] }[]; declarations?: string[] }
  | { kind: 'block'; blockers: { r: string; attackers: string[] }[]; declarations?: string[] };

/** Attack and block choices as one shape: each creature and what it may be paired with. */
export const pairChoices = (c: ReviewChoices): { kind: 'attack' | 'block'; rows: { r: string; with: string[] }[] } | undefined =>
  c.kind === 'attack' ? { kind: 'attack', rows: c.attackers.map((a) => ({ r: a.r, with: a.targets })) }
    : c.kind === 'block' ? { kind: 'block', rows: c.blockers.map((b) => ({ r: b.r, with: b.attackers })) }
      : undefined;
export interface ReviewPrompt { v: number; board: SeatView; history: HistoryLine[]; history_partial?: boolean; choices?: ReviewChoices }
export interface ReviewReveal {
  played: HistoryLine[]; continuation: HistoryLine[]; game_result?: 'won' | 'lost' | 'draw'; match_result?: 'won' | 'lost';
  /** The key of the play that was made, when it was one of the choices. */
  play?: string;
}

/** One decision in a log, as the curator picks from them (phase-server /review/index). */
export interface IndexEntry {
  ordinal: number; line: number; actor: number; game: number; turn: number; phase: string;
  prompt?: string; label: string; verified: boolean; taken_back?: boolean; ms?: number;
}

export const CONFIDENCE = ['low', 'medium', 'high'] as const;
export type Confidence = (typeof CONFIDENCE)[number];
export const OUTCOMES = { keep: 'Keep plan', guide: 'Change the guide', drill: 'Drill it', rule: 'Check the rules' } as const;
export type Outcome = keyof typeof OUTCOMES;

export interface Review {
  id: string;
  /** The decision: which log, the action's place in it (ordinal and line), and a digest of the file. */
  recordId: string;
  logDigest: string;
  ordinal: number;
  line: number;
  seat: number;
  question: string;
  prompt: ReviewPrompt;
  reveal: ReviewReveal;
  /** Player ids asked to answer. Empty: anyone. */
  assignedTo: string[];
  createdBy?: string;
  createdAt: string;
  resolution?: { outcome: Outcome; note: string; owner?: string; questionId?: string; by?: string; at: string };
  /** Put in teammates' queues by the ranking, with why it was picked. */
  auto?: { reasons: string[]; score?: number; assigned?: Record<string, string> };
  /** The Question opened when blind answers split. */
  splitQuestionId?: string;
}

/** `play` is a choice key, or OTHER_PLAY for something not listed; absent on prompts without choices. */
export interface Answer { line: string; why: string; confidence: Confidence; at: string; play?: string }
export const OTHER_PLAY = 'other';
export interface ReviewAnswer {
  /** `${reviewId}:${playerId}` */
  id: string;
  reviewId: string;
  playerId: string;
  /** Absent when the player chose to see the answer without committing one. */
  first?: Answer;
  /** Later changes; the first answer is kept as it was. */
  revisions: Answer[];
  seenAt: string;
  restAt?: string;
}

const PHASES: Record<string, string> = {
  Untap: 'Untap', Upkeep: 'Upkeep', Draw: 'Draw step', PreCombatMain: 'First main', BeginCombat: 'Beginning of combat',
  DeclareAttackers: 'Declare attackers', DeclareBlockers: 'Declare blockers', FirstStrikeDamage: 'First-strike damage',
  CombatDamage: 'Combat damage', EndCombat: 'End of combat', PostCombatMain: 'Second main', End: 'End step', Cleanup: 'Cleanup',
};
export const phaseLabel = (p: string) => PHASES[p] ?? p.replace(/([a-z])([A-Z])/g, '$1 $2');

/** "DeclareBlockers" -> "Declare blockers" */
export const kindLabel = (k: string) => k.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/ ([A-Z])/g, (_, c: string) => ' ' + c.toLowerCase());

/** A neutral title that says where, not what happened: "Game 2 · Turn 4 · Declare blockers". */
export const reviewTitle = (p: ReviewPrompt) => `Game ${p.board.game} · Turn ${p.board.turn} · ${phaseLabel(p.board.phase)}`;

export const DEFAULT_QUESTION = 'What would you do here, and what are you playing around?';

/**
 * Whether two player names are one person. Matches are filed with the seat's spelling while
 * accounts are matched case-insensitively (app.ts ingest), so "sam" and "Sam" are one player.
 */
export const samePlayer = (a: string | undefined, b: string | undefined) =>
  !!a && !!b && a.trim().toLowerCase() === b.trim().toLowerCase();

// ---------- plays ----------

const refNames = (b: SeatView) => {
  const m = new Map<string, string>();
  for (const side of [b.you, b.opponent]) for (const p of side.battlefield) if (p.name) m.set(p.r, p.name);
  return m;
};

/**
 * The canonical key for a picked play, or undefined when it is not one of the choices. Attack and
 * block picks may come in any order; the key lists them in the prompt's order.
 */
export function canonicalPlay(choices: ReviewChoices, key: string): string | undefined {
  if (key === OTHER_PLAY) return key;
  if (choices.kind === 'plays') return choices.plays.some((p) => p.key === key) ? key : undefined;
  const pc = pairChoices(choices)!;
  const colon = key.indexOf(':');
  if (colon < 0 || key.slice(0, colon) !== pc.kind) return undefined;
  const rest = key.slice(colon + 1);
  const parts = rest ? rest.split(',') : [];
  if (new Set(parts).size !== parts.length) return undefined;
  const pairs = parts.map((x) => x.split('>'));
  if (!pairs.every((p) => p.length === 2 && pc.rows.some((o) => o.r === p[0] && o.with.includes(p[1])))) return undefined;
  // A creature attacks one thing (CR 508.1b); the picker blocks with each creature once too.
  if (new Set(pairs.map((p) => p[0])).size !== pairs.length) return undefined;
  const ordered: string[] = [];
  for (const o of pc.rows) for (const w of o.with) if (parts.includes(`${o.r}>${w}`)) ordered.push(`${o.r}>${w}`);
  const canonical = `${pc.kind}:${ordered.join(',')}`;
  // The declaration as a whole must be legal (CR 508.1, CR 509.1), not just each pair.
  if (choices.declarations && !choices.declarations.includes(canonical)) return undefined;
  return canonical;
}

/** Words for a play key on this board: "Cast Shock", "Attack with Grizzly Bears", "No blocks". */
export function playLabel(prompt: ReviewPrompt, key: string): string {
  if (key === OTHER_PLAY) return 'Something else';
  const c = prompt.choices;
  if (c?.kind === 'plays') return c.plays.find((p) => p.key === key)?.label ?? key;
  const names = refNames(prompt.board);
  const name = (r: string) => (r === 'opponent' ? 'the opponent' : names.get(r) ?? 'a creature');
  const rest = key.slice(key.indexOf(':') + 1);
  const parts = rest ? rest.split(',') : [];
  if (key.startsWith('attack:')) {
    if (!parts.length) return 'No attack';
    const pairs = parts.map((x) => x.split('>'));
    // Everything at the opponent reads as "Attack with A, B"; otherwise say what each attacks.
    if (pairs.every(([, t]) => t === 'opponent')) return `Attack with ${pairs.map(([r]) => name(r)).join(', ')}`;
    return pairs.map(([r, t]) => `${name(r)} attacks ${name(t)}`).join(', ');
  }
  if (key.startsWith('block:')) {
    if (!parts.length) return 'No blocks';
    return parts.map((x) => { const [b, a] = x.split('>'); return `${name(b)} blocks ${name(a)}`; }).join(', ');
  }
  return key;
}

export interface SpreadRow { key: string; label: string; count: number; players: string[]; played: boolean }

/** How the blind first answers split over plays, most picked first. "Something else" is listed but never counts as agreement. */
export function playSpread(prompt: ReviewPrompt, played: string | undefined, answers: { player: string; play?: string }[]): SpreadRow[] {
  const rows = new Map<string, SpreadRow>();
  for (const a of answers) {
    if (!a.play) continue;
    const row = rows.get(a.play) ?? { key: a.play, label: playLabel(prompt, a.play), count: 0, players: [], played: a.play === played };
    row.count++; row.players.push(a.player);
    rows.set(a.play, row);
  }
  return [...rows.values()].sort((x, y) => y.count - x.count || Number(x.key === OTHER_PLAY) - Number(y.key === OTHER_PLAY));
}

/** Enough blind answers to judge, and how many picked the most common listed play. */
export const AGREEMENT = { minAnswers: 4, minSame: 3 } as const;
export type Agreement = 'open' | 'agreed' | 'split';
export function agreement(spread: SpreadRow[]): Agreement {
  const counted = spread.reduce((n, r) => n + r.count, 0);
  if (counted < AGREEMENT.minAnswers) return 'open';
  const top = spread.find((r) => r.key !== OTHER_PLAY)?.count ?? 0;
  return top >= AGREEMENT.minSame ? 'agreed' : 'split';
}
