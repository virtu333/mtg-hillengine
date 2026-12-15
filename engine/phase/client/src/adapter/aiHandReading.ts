/**
 * Fork (mtg-hillengine): hand reading for the team bot.
 *
 * A bot whose AI label carries `+lists=closed` doesn't know its opponent's
 * list. It assumes they are on one of a set of candidate lists, which the
 * client installs in the engine before the bot's first decision. The team
 * build supplies the team's own decks (config/teamClosedDecklists.ts).
 */

/** A list the bot may assume its opponent is on. `main` holds one name per copy. */
export interface ClosedDecklist {
  name: string;
  weight?: number;
  main: string[];
}

/** One card's chance to be in the opponent's hand, as the bot read it. */
export interface AiHandReadCard {
  name: string;
  chance: number;
}

/** What the bot's read rests on (engine `hand_reading::EvidenceNote`). */
export type AiHandReadEvidence =
  | { kind: "kept"; cards: number; lands_in_play: number }
  | { kind: "no_land_drop"; turn: number }
  | { kind: "unspent_mana"; turn: number; mana: number }
  | { kind: "tapped_land_drop"; turn: number }
  | { kind: "curve"; turn: number; spent: number; mana: number }
  | { kind: "land_choice"; turn: number }
  | { kind: "passed_on_spell"; turn: number; mana: number }
  | { kind: "held_through_turn"; turn: number; mana: number }
  | { kind: "top_unplayed"; turn: number };

/** The bot's read of one opponent at one checkpoint (engine `hand_reading::ReadRecord`). */
export interface AiHandRead {
  game: number;
  turn: number;
  opponent: number;
  reason: "end_of_turn" | "reveal";
  read: {
    hand_size: number;
    cards: AiHandReadCard[];
    evidence: AiHandReadEvidence[];
    /** Closed lists only: [list name, chance]. */
    lists: [string, number][];
  };
}

let source: (() => ClosedDecklist[]) | null = null;

/** Set where closed-decklist candidates come from. */
export function setClosedDecklistSource(next: (() => ClosedDecklist[]) | null): void {
  source = next;
}

export function closedDecklists(): ClosedDecklist[] {
  return source?.() ?? [];
}

/** Whether an AI label asks for closed decklists (`Medium+read=standard+lists=closed`). */
export function wantsClosedDecklists(label: string): boolean {
  return label.split("+").some((part) => part.trim().toLowerCase() === "lists=closed");
}

/** The difficulty part of an AI label: `VeryHard+read=standard` is `VeryHard`. */
export function baseDifficulty(label: string): string {
  return label.split("+")[0].trim();
}
