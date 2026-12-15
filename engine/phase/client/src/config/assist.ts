import type { AssistMode } from "../adapter/types.ts";
import { useGameStore } from "../stores/gameStore.ts";

/**
 * Team play (mtg-hillengine fork, not upstream): how much help the table
 * gives in a match. The host picks it in the workspace's Play sheet; it rides
 * the start URL (`?assist=rehearsal|practice|review`) into the match config,
 * so it is the same for both players and the bot, every game of the match,
 * and the server reports it with the result.
 *
 * Every mode shows what the rules require: a revealed hand, a private look at
 * a library, a card on the stack. The modes differ in what the table adds on
 * top. Table code asks `useAssist().features` before drawing an aid; it never
 * reads the mode name directly, so a mode's contents can change in one place.
 */
export const ASSIST_MODES: readonly AssistMode[] = ["Rehearsal", "Practice", "Review"];

export const DEFAULT_ASSIST: AssistMode = "Practice";

/** What players see for each mode: "table help off / on / study" (workspace shared/model.ts ASSIST_INFO). */
export const ASSIST_LABEL: Record<AssistMode, string> = { Rehearsal: "Off", Practice: "On", Review: "Study" };

/** What each mode allows. */
export interface AssistFeatures {
  /** Ask the other player to take an action back. The engine refuses it in a rehearsal too. */
  takebacks: boolean;
  /**
   * Keep cards you have seen on the table after the moment passes: the rest
   * of a hand Duress revealed, a top card a Bauble showed. Seeing them at the
   * moment itself is required information and is never gated.
   */
  knownCards: boolean;
  /** The opponent's cards seen this game and in earlier games of the match. */
  opponentHistory: boolean;
  /** Remaining-deck counts and draw odds. */
  drawOdds: boolean;
  /** The hand-reading practice panel. */
  readPanel: boolean;
  /**
   * After the match, score the read panel's marks against the opponent's real
   * hands at the time. Only once the match is over: between games of a match
   * her hands stay hidden, as they would leak her list.
   */
  readCheckAfterMatch: boolean;
  /** Go back to an earlier point to try another line. */
  branching: boolean;
  /** After the match, look at everything that was hidden (both libraries in order, replay with all cards). */
  fullInfoAfterMatch: boolean;
}

/**
 * The features a mode allows. In a rehearsal, memory aids (known cards,
 * opponent history) are off unless the player turns them on for themselves,
 * as a player may keep notes at a paper event; odds and the read panel stay off.
 */
export function assistFeatures(mode: AssistMode, rehearsalMemoryAids = false): AssistFeatures {
  switch (mode) {
    case "Rehearsal":
      return {
        takebacks: false,
        knownCards: rehearsalMemoryAids,
        opponentHistory: rehearsalMemoryAids,
        drawOdds: false,
        readPanel: false,
        readCheckAfterMatch: false,
        branching: false,
        fullInfoAfterMatch: false,
      };
    case "Review":
      return {
        takebacks: true,
        knownCards: true,
        opponentHistory: true,
        drawOdds: true,
        readPanel: true,
        readCheckAfterMatch: true,
        branching: true,
        fullInfoAfterMatch: true,
      };
    case "Practice":
    default:
      return {
        takebacks: true,
        knownCards: true,
        opponentHistory: true,
        drawOdds: true,
        readPanel: true,
        readCheckAfterMatch: true,
        branching: false,
        fullInfoAfterMatch: false,
      };
  }
}

/** Reads the workspace's `?assist=` value. Anything else is Practice. */
export function assistFromQuery(value: string | null | undefined): AssistMode {
  switch (value?.trim().toLowerCase()) {
    case "rehearsal":
      return "Rehearsal";
    case "review":
      return "Review";
    default:
      return DEFAULT_ASSIST;
  }
}

/** The `?assist=` value for a mode. */
export function assistQueryValue(mode: AssistMode): string {
  return mode.toLowerCase();
}

/** The current match's mode. Games without one (older saves, Phase's own setup) are Practice. */
export function currentAssist(matchConfig: { assist?: AssistMode } | null | undefined): AssistMode {
  const mode = matchConfig?.assist;
  return mode && ASSIST_MODES.includes(mode) ? mode : DEFAULT_ASSIST;
}

/** The match's mode and what it allows. */
export function useAssist(): { mode: AssistMode; features: AssistFeatures } {
  const mode = useGameStore((s) => currentAssist(s.gameState?.match_config));
  return { mode, features: assistFeatures(mode) };
}
