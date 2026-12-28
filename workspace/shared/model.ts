/** Workspace records. Stored as JSON documents by the server. */
import type { DeckLists, Entry } from './decklist.ts';
import type { GuideBranch } from './guide.ts';

export type Id = string;

export interface PlayerPrefs {
  /** Phase stop settings, as the game client stores them. */
  stops?: { phase: string; scope: string }[];
}

/** Someone who plays. With a password or Discord account it is also a sign-in profile. */
export interface Player {
  id: Id;
  name: string;
  createdAt: string;
  passwordHash?: string;
  discordId?: string;
  discordName?: string;
  admin?: boolean;
  disabled?: boolean;
  prefs?: PlayerPrefs;
}

export interface Deck {
  id: Id;
  name: string;
  format: string;
  /**
   * Where the deck came from: "ours" for the team's own lists, "gauntlet" for the meta's.
   * It only names the deck in the game client ("(team)" / "(gauntlet)"); every deck has the same
   * features, and what the team is working on is `focus`.
   */
  kind: 'ours' | 'gauntlet';
  /** Pinned to the top as a deck the team is putting time into now. Unset means it follows `kind`. */
  focus?: boolean;
  /** Share of the metagame, 0..1. Used to weight matchups. */
  fieldShare?: number;
  /** The MTGGoldfish archetype whose share this deck takes in a meta refresh (server/meta.ts). */
  metaSlug?: string;
  archived?: boolean;
  /** The card whose picture stands for the deck, when someone picked one. Unset: chosen from the list (shared/deckArt.ts). */
  art?: string;
  createdAt: string;
}

/**
 * One pin or unpin, so the team can see which decks were its focus while testing for an event.
 * The first change also writes a `baseline` entry for every deck that was a focus deck before history began.
 */
export interface PinChange { id: Id; deckId: Id; format: string; focus: boolean; by?: string; baseline?: boolean; at: string }

/** Whether the deck is pinned as a focus deck. Decks from before pins follow their kind. */
export const isFocus = (d: Pick<Deck, 'focus' | 'kind'>): boolean => d.focus ?? d.kind === 'ours';

export interface DeckVersion extends DeckLists {
  id: Id;
  deckId: Id;
  number: number;
  parentId?: Id;
  /** sha-256 of the canonical list, first 12 hex chars shown as the checksum. */
  hash: string;
  notes: string;
  source: 'arena' | 'mtgo' | 'text' | 'edit' | 'engine';
  /** Name of the variant this version belongs to. Unset for the deck's main line. */
  variant?: string;
  /** Set on the first version of a variant started for an event's list ("Start my list"). */
  eventId?: Id;
  createdBy?: string;
  createdAt: string;
}

/** What a player picked in the workspace's Play sheet. Ingest uses it to file the match. */
/**
 * How much help the game table gave both players in a match, picked in the Play sheet. Every
 * mode shows what the rules require (reveals, private looks). Rehearsal adds nothing and has no
 * takebacks; practice adds memory aids, odds and the read panel; review also allows branching and
 * a full-information look after the match, so review matches never count in win rates.
 * The game client's own copy is engine/phase/client/src/config/assist.ts.
 */
export type AssistMode = 'rehearsal' | 'practice' | 'review';
export const ASSIST_MODES: readonly AssistMode[] = ['rehearsal', 'practice', 'review'];
export const ASSIST_INFO: Record<AssistMode, { label: string; line: string }> = {
  rehearsal: { label: 'Off', line: 'Like a tournament: only what the rules show, no takebacks.' },
  practice: { label: 'On', line: 'Takebacks and table aids allowed.' },
  review: { label: 'Study', line: 'For trying other lines. Not counted in win rates.' },
};

export interface PlayIntent {
  id: Id;
  /** Profile name, as the game client reports it. */
  player: string;
  versionId: Id;
  mode: 'practice' | 'counted' | 'question';
  questionId?: Id;
  /** The table help picked with it. The match record's own mode wins when both are there. */
  assist?: AssistMode;
  /** The lobby game this pick hosted or joined. Its host's pick decides how the match is filed. */
  openGameId?: Id;
  createdAt: string;
}

/** Whether players see each other's lists: open (the exact 75) or closed (as at a tournament). */
export type ListPolicy = 'open' | 'closed';

/**
 * A teammate game opened from the Play sheet. It is listed in the lobby while the host's game page
 * says it is still waiting; a teammate picks it and only chooses their own deck. The host's pick
 * (best-of, table help, lists, counted or a question) holds for the match and for filing it.
 */
export interface OpenGame {
  id: Id;
  /** Host's profile name. */
  host: string;
  versionId: Id;
  format: string;
  match: 'bo1' | 'bo3';
  assist: AssistMode;
  lists: ListPolicy;
  mode: PlayIntent['mode'];
  /** The host left "Counts" as it was. Outside Standard the match then counts only if the joiner's list has no known card problems either. */
  modeAuto?: true;
  questionId?: Id;
  /** The game code the host's client asks the game server for, so a join link needs no lookup. */
  code: string;
  /** Open until the game starts, or the host stops or opens another. */
  status: 'open' | 'started' | 'closed';
  /** The last time the host's game page said it is still waiting. */
  seenAt?: string;
  /** Who took the seat and with which list. A claim lapses if the game hasn't started in a few minutes. */
  joiner?: string;
  joinerVersionId?: Id;
  joinedAt?: string;
  /** The current claim's id: a joiner's page gives the seat up by it, so a late request can't free a newer claim. */
  claimId?: Id;
  /** Every claim on the seat, oldest first: the match is checked against the list its actual joiner claimed with. */
  claims?: { id: Id; player: string; versionId: Id; at: string; left?: true }[];
  /** The match record filed for this game. A later game under the same code (a rematch) isn't this one. */
  filedRecordId?: string;
  /** When the game began, and when its result was filed. A started game with no result yet can be rejoined. */
  startedAt?: string;
  filedAt?: string;
  createdAt: string;
}

/** A started teammate game of this player's that has no result yet: it can be picked up again. */
export interface GameInProgress {
  id: string;
  /** The game's code on the game site; the Rejoin link names it. */
  code: string;
  opponent: string;
  match: 'bo1' | 'bo3';
  mode: PlayIntent['mode'];
  assist: AssistMode;
  startedAt: string;
}

/** A lobby row as the workspace shows it. The host's deck is left out under closed lists. */
export interface LobbyEntry {
  id: Id;
  host: string;
  mine: boolean;
  /** opening: the host's game page hasn't checked in yet; joining: a teammate took the seat. */
  state: 'opening' | 'waiting' | 'joining' | 'started' | 'closed' | 'gone';
  match: OpenGame['match'];
  assist: AssistMode;
  lists: ListPolicy;
  mode: OpenGame['mode'];
  modeAuto?: true;
  question?: { id: Id; number: number; title: string };
  deck?: { id: Id; name: string; colors: { color: string; cards: number }[] };
  format: string;
  joiner?: string;
  createdAt: string;
}

/** How a session's results may be used. See the spec's "Session modes and evidence labels". */
export type SessionMode = 'exploration' | 'counted' | 'controlled' | 'rehearsal' | 'ladder' | 'tournament';

/** `tip` is the one line a new teammate sees on hover. */
export const MODE_INFO: Record<SessionMode, { label: string; allows: string; counts: string; isData: boolean; tip: string }> = {
  exploration: { label: 'Not counted', allows: 'Open hands, coaching, takebacks, forced draws', counts: 'Ideas and drills. Never a win-rate sample.', isData: false, tip: 'Takebacks and coaching allowed. Kept, but not in win rates.' },
  counted: { label: 'Counted', allows: 'Normal play, no coaching or takebacks', counts: 'Team games that count toward win rates without a set question', isData: true, tip: 'Normal play between teammates. Counts toward win rates.' },
  controlled: { label: 'Question test', allows: 'Locked lists and guides, normal information, no coaching, every assigned match counted', counts: 'Human comparative evidence', isData: true, tip: 'Played to answer a question, with lists and guides locked. Counts.' },
  rehearsal: { label: 'Mock tournament', allows: 'Event clock, paper procedure, no assistance', counts: 'Readiness: pace and execution', isData: true, tip: 'Tournament conditions: event clock, no help. Counts.' },
  ladder: { label: 'MTGO / Arena', allows: 'Real opponents on MTGO or Arena', counts: 'Field evidence: real opponents, unknown lists', isData: true, tip: 'Real opponents on MTGO or Arena. Counts.' },
  tournament: { label: 'Tournament', allows: 'Rounds at a real event', counts: 'Field evidence: real opponents at an event', isData: true, tip: 'Rounds played at a real event. Counts.' },
};

/** Every mode that goes into win rates, as the analytics endpoints take them. */
export const COUNTED_MODES = (Object.keys(MODE_INFO) as SessionMode[]).filter((m) => MODE_INFO[m].isData).join(',');

/** Loss reasons the team already uses in its sheets. Free text is allowed too. */
export const LOSS_REASONS = ['Matchup', 'Correct lines', 'Sideboarding', 'Op deck familiarity', 'Mana utilization', 'Mulligans and draws'] as const;

/** What players see for a stored loss reason. Stored values stay as they are so old tags still add up. */
export const LOSS_REASON_LABELS: Record<string, string> = { 'Correct lines': 'Play mistakes', 'Op deck familiarity': "Didn't know their deck", 'Mana utilization': 'Mana use' };
export const lossReasonLabel = (reason: string): string => LOSS_REASON_LABELS[reason] ?? reason;

export interface Session {
  id: Id;
  title: string;
  date: string;
  mode: SessionMode;
  /**
   * Set on the day sessions the workspace files games into (team games, engine games, ladder,
   * question days), so each format gets its own. Sessions made by hand can hold either format;
   * every match carries its own.
   */
  format?: string;
  questionId?: Id;
  /** The tracked event whose rounds this session holds (shared/events.ts). One per event. */
  eventId?: Id;
  notes: string;
  /** The profile that made it by hand. Day sessions the workspace files games into have none. */
  createdBy?: string;
  endedAt?: string;
  createdAt: string;
}

export interface Game {
  number: number;
  /** True when side A was on the play. */
  aOnPlay: boolean;
  winner: 'a' | 'b' | 'draw';
  turns?: number;
  /** Tag for why the loser lost, e.g. "flood", "screw", "Glissa unanswered". */
  lossReason?: string;
  /** What happened and what mattered, in the logger's words. */
  note?: string;
  seed?: string;
}

export interface Match {
  id: Id;
  sessionId: Id;
  /**
   * The format the match was played in. Both decks belong to it, and every grid, export and
   * record reads it from here. Set from the engine's record, or from our deck when logged by hand.
   * Unset only on matches stored before matches carried a format: readers infer it from the decks
   * (resolveFormats in shared/analytics.ts) and the format backfill writes it down.
   */
  format?: string;
  /** Side A: usually our deck. */
  aVersionId: Id;
  /** The opponent's exact list, when known. */
  bVersionId?: Id;
  /** The opponent's deck (archetype). Always set; for ladder opponents it is often the only thing known. */
  bDeckId?: Id;
  aPlayer?: string;
  bPlayer?: string;
  games: Game[];
  /** Who won the match when it wasn't decided by games, e.g. a concession between games. */
  winner?: 'a' | 'b';
  /** Set false while the match is still being played. Only complete matches count. */
  complete: boolean;
  /** A takeback or revealed hand downgrades a match to exploration. */
  modeOverride?: SessionMode;
  /** How much help the game table gave (engine games). Unset for matches logged by hand and older records. */
  assist?: AssistMode;
  source: 'manual' | 'engine';
  /** Where a manual match was played: MTGO, Arena, paper. */
  venue?: string;
  engine?: { name: string; version: string; recordId?: string; seed?: string };
  /** Macro takeaways for the matchup. */
  notes: string;
  /** Match-level loss reasons, e.g. "Sideboarding". See LOSS_REASONS. */
  lossReasons?: string[];
  tags: string[];
  /** The profile that logged it by hand. Engine matches have none; their players own them. */
  createdBy?: string;
  /** Who may watch the match's replay: the whole team (default) or only the two players (and admins). */
  replayAccess?: ReplayAccess;
  createdAt: string;
}

/** Who may watch a recorded match's replay. */
export type ReplayAccess = 'team' | 'players';

/**
 * A player's note on one game, written on the game table's result screen. Games are reported
 * when the match ends, so a note can arrive before its match exists: it waits here, keyed by
 * the engine's match key (the record id without its seed, e.g. "ABCD-3"), and is copied into
 * the match's game when both are there. The game keeps one line per player ("Sam: ...").
 */
/**
 * A game table report. A "hang" (the default, from before kinds) comes from the
 * Phase client's watchdog: a prompt waited on the player with nothing on screen
 * to answer it. A "player" report is someone pressing Report a problem: their
 * note plus what their own screen showed (no hidden information). Feedback
 * from workspace pages is a "player" report with table "workspace" and the page.
 */
export interface TableReport {
  id: Id;
  kind?: 'hang' | 'player';
  player: string;
  /** Game code and generation, when the client knew it. */
  key?: string;
  /** The engine's WaitingFor kind: the one with no control (hang), or the one current when reported. */
  prompt?: string;
  /** Hang only: how long it had been waiting when reported, in seconds. */
  waited?: number;
  table: 'new' | 'phase' | 'workspace';
  /** Workspace feedback: the page it was sent from (the hash route). */
  page?: string;
  /** Player reports: the note, turn and step, the last lines of that player's log, client build, game mode. */
  note?: string;
  turn?: number;
  step?: string;
  log?: string[];
  client?: string;
  mode?: string;
  createdAt: string;
}

export interface GameNote {
  id: Id;
  /** The engine's record id up to the seed: game code and generation. */
  key: string;
  game: number;
  player: string;
  note: string;
  /** The writer's own loss reason for a game they lost. See LOSS_REASONS. */
  lossReason?: string;
  matchId?: Id;
  /** The reason this note last put on its game ('' for none): a reason is filed once per change. */
  reasonFiled?: string;
  createdAt: string;
  updatedAt: string;
}

/** A recorded voice note about a match or one of its games. Audio lives in DATA_DIR/voice. */
export interface VoiceNote {
  id: Id;
  /** Unset until the match it was recorded for is saved. */
  matchId?: Id;
  /** Game number, or 0 for the whole match. */
  game: number;
  mime: string;
  bytes: number;
  /** Who recorded it. Unset on recordings from before this was kept. */
  createdBy?: string;
  createdAt: string;
}

export interface Question {
  id: Id;
  number: number;
  title: string;
  /** The decision the answer feeds, e.g. "Register Izzet or Golgari". */
  decision: string;
  owner: string;
  /** Chance the answer changes the decision, 0..1. */
  pChange: number;
  /** Cost of being wrong: 1 low, 3 medium, 10 high. */
  cost: number;
  hours: number;
  status: 'open' | 'testing' | 'answered' | 'dropped';
  answer?: string;
  /** Captain's manual placement: lower comes first. Requires a reason. */
  captainRank?: number;
  captainReason?: string;
  /** The tracked event the answer is needed for (shared/events.ts). */
  eventId?: Id;
  /** Questions from before they had a format are Standard's (`questionFormat`). */
  format?: string;
  createdAt: string;
}
export const questionFormat = (q: Pick<Question, 'format'>) => q.format ?? 'standard';

export const questionScore = (q: Pick<Question, 'pChange' | 'cost' | 'hours'>) => (q.hours > 0 ? (q.pChange * q.cost) / q.hours : 0);

export interface Guide {
  id: Id;
  deckVersionId: Id;
  branches: GuideBranch[];
  frozen: boolean;
  createdAt: string;
  updatedAt: string;
  /** Who made the last change, when a signed-in player did. */
  updatedBy?: string;
}

/** An earlier state of a sideboard guide, kept so it can be restored: who left it so, and when. */
export interface GuideSave {
  id: Id;
  guideId: Id;
  branches: GuideBranch[];
  by?: string;
  at: string;
}

export interface Packet {
  id: Id;
  event: string;
  /** The tracked event it is for (shared/events.ts). Older packets have only the name. */
  eventId?: Id;
  date: string;
  pilot: string;
  deckVersionId: Id;
  guideId?: Id;
  /** Copy of the guide's branches at freeze time, so later edits never change a release. */
  guideSnapshot?: GuideBranch[];
  hardKeeps: string;
  risks: string;
  minorityView: string;
  release: number;
  /** Packets with the same lineage are releases of one packet. */
  lineage: Id;
  checksum: string;
  createdAt: string;
}

export type { Entry };
