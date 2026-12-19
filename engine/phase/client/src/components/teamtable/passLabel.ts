import type { PassDestination, Phase } from "../../adapter/types.ts";

const STEP_WORDS: Record<Phase, string | null> = {
  Untap: null,
  Upkeep: "To upkeep",
  Draw: "To draw",
  PreCombatMain: "To main",
  BeginCombat: "To combat",
  // From Begin combat: already in combat, the next step is attacks.
  DeclareAttackers: "To attacks",
  DeclareBlockers: "To blocks",
  CombatDamage: "To damage",
  EndCombat: "End combat",
  PostCombatMain: "To second main",
  End: "To end step",
  Cleanup: null,
};

/**
 * What the main button says when passing would move the game on: the step the
 * engine says a pass leads to (`derived.pass_destination`), in table words.
 * Leaving your own turn reads "End turn"; leaving theirs, "To your turn". A
 * pass that stops at your own end step says so: the turn doesn't end there.
 */
export function passLabel(destination: PassDestination | null | undefined, myTurn: boolean): string {
  if (!destination) return "Pass";
  switch (destination.type) {
    case "Resolve":
      return "Resolve";
    case "Unknown":
      return "Pass";
    case "NextTurn":
      return myTurn ? "End turn" : "To your turn";
    case "Step":
      if (destination.data === "Cleanup") {
        return myTurn ? "End turn" : "To your turn";
      }
      return STEP_WORDS[destination.data] ?? "Pass";
  }
}
