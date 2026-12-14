import type { GameState, PhaseStop } from "../adapter/types";
import { usePreferencesStore } from "./preferencesStore";

/**
 * Starting stops for a fixed-stops game (a team's match server). There the
 * engine stops you only at your stops, your own main phases and anything an
 * opponent puts on the stack, so these cover the instant-speed windows people
 * use most: the opponent's upkeep, combat and end step, declare attackers on
 * both sides (on your turn, the window to remove a blocker after attacking and
 * before blocks), and blocks on both sides. Everyone can change them in the
 * stop editor.
 */
export const TEAM_STOPS: readonly PhaseStop[] = [
  { phase: "Upkeep", scope: "OpponentsTurns" },
  { phase: "BeginCombat", scope: "OpponentsTurns" },
  { phase: "DeclareAttackers", scope: "AllTurns" },
  { phase: "DeclareBlockers", scope: "AllTurns" },
  { phase: "End", scope: "OpponentsTurns" },
];

/** The first team preset, which had no stop on your own declare attackers step.
 *  A player still on it exactly is moved to the current preset. */
const FIRST_TEAM_STOPS: readonly PhaseStop[] = [
  { phase: "Upkeep", scope: "OpponentsTurns" },
  { phase: "BeginCombat", scope: "OpponentsTurns" },
  { phase: "DeclareAttackers", scope: "OpponentsTurns" },
  { phase: "DeclareBlockers", scope: "AllTurns" },
  { phase: "End", scope: "OpponentsTurns" },
];

function sameStops(a: readonly PhaseStop[], b: readonly PhaseStop[]): boolean {
  return a.length === b.length && a.every((stop, i) => stop.phase === b[i].phase && stop.scope === b[i].scope);
}

let seededGeneration: number | null = null;

/**
 * In a fixed-stops game, give a player who has no stops (or still has the first
 * team preset) the team set, once per game session: clearing them during the
 * game is respected.
 */
export function seedTeamStops(gameState: GameState, generation: number): void {
  if (!gameState.format_config?.fixed_stops || seededGeneration === generation) return;
  seededGeneration = generation;
  const { phaseStops, setPhaseStops } = usePreferencesStore.getState();
  if (phaseStops.length === 0 || sameStops(phaseStops, FIRST_TEAM_STOPS)) {
    setPhaseStops(TEAM_STOPS.map((stop) => ({ ...stop })));
  }
}

/** Test hook. */
export function resetTeamStopsSeedForTest(): void {
  seededGeneration = null;
}
