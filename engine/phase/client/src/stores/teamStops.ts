import type { GameState, PhaseStop } from "../adapter/types";
import { usePreferencesStore } from "./preferencesStore";

/**
 * Starting stops for a fixed-stops game (a team's match server). There the
 * engine stops you only at your stops, your own main phases and anything an
 * opponent puts on the stack, so these cover the instant-speed windows people
 * use most: the opponent's upkeep, combat and end step, and blocks on both
 * sides. Everyone can change them in the stop editor.
 */
export const TEAM_STOPS: readonly PhaseStop[] = [
  { phase: "Upkeep", scope: "OpponentsTurns" },
  { phase: "BeginCombat", scope: "OpponentsTurns" },
  { phase: "DeclareAttackers", scope: "OpponentsTurns" },
  { phase: "DeclareBlockers", scope: "AllTurns" },
  { phase: "End", scope: "OpponentsTurns" },
];

let seededGeneration: number | null = null;

/**
 * In a fixed-stops game, give a player who has no stops the team set, once per
 * game session: clearing them during the game is respected.
 */
export function seedTeamStops(gameState: GameState, generation: number): void {
  if (!gameState.format_config?.fixed_stops || seededGeneration === generation) return;
  seededGeneration = generation;
  const { phaseStops, setPhaseStops } = usePreferencesStore.getState();
  if (phaseStops.length === 0) setPhaseStops(TEAM_STOPS.map((stop) => ({ ...stop })));
}

/** Test hook. */
export function resetTeamStopsSeedForTest(): void {
  seededGeneration = null;
}
