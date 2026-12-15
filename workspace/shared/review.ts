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
export interface ReviewPrompt { v: number; board: SeatView; history: HistoryLine[]; history_partial?: boolean }
export interface ReviewReveal { played: HistoryLine[]; continuation: HistoryLine[]; game_result?: 'won' | 'lost' | 'draw'; match_result?: 'won' | 'lost' }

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
}

export interface Answer { line: string; why: string; confidence: Confidence; at: string }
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
