import { create } from "zustand";

import type { GameState, Phase, PhaseStop } from "../adapter/types";
import { usePreferencesStore } from "./preferencesStore";

/**
 * One-turn stops: steps a player marked on the step bar for the current turn
 * alone (MTGO's one-turn stops). They are sent to the engine with the saved
 * stops as `OnlyTurn` stops, but never saved: they belong to one turn of one
 * game, and a new turn or game drops them.
 */
interface TurnStopsState {
  game: number;
  turn: number;
  phases: readonly Phase[];
  /** Marks or unmarks `phase` for the given game and turn (a new turn starts a fresh set). */
  toggle: (phase: Phase, game: number, turn: number) => void;
  /** Drops every mark. */
  clear: () => void;
}

export const useTurnStops = create<TurnStopsState>((set, get) => ({
  game: 0,
  turn: 0,
  phases: [],
  toggle: (phase, game, turn) => {
    const current = get();
    const phases = current.game === game && current.turn === turn ? current.phases : [];
    set({
      game,
      turn,
      phases: phases.includes(phase) ? phases.filter((p) => p !== phase) : [...phases, phase],
    });
  },
  clear: () => {
    if (get().phases.length > 0) set({ phases: [] });
  },
}));

/**
 * Drops the marks once the game is on another turn, another game of the
 * match, or another game altogether (a new session starts its turns and game
 * numbers again, and a takeback can go back a turn): a mark never comes back.
 */
export function pruneTurnStops(session: number, state: Pick<GameState, "turn_number" | "game_number"> | null | undefined): void {
  const marks = useTurnStops.getState();
  if (marks.phases.length === 0) return;
  if (!state || markedSession !== session || marks.game !== (state.game_number ?? 1) || marks.turn !== state.turn_number) {
    marks.clear();
  }
}

/** The game session the current marks were made in. */
let markedSession: number | null = null;

/** Marks `phase` for this turn of this game session (the step bar's click). */
export function toggleTurnStop(phase: Phase, session: number, game: number, turn: number): void {
  if (markedSession !== session) useTurnStops.getState().clear();
  markedSession = session;
  useTurnStops.getState().toggle(phase, game, turn);
}

/** The one-turn stops that apply in this state: none once their turn or game is over. */
export function oneTurnPhases(state: Pick<GameState, "turn_number" | "game_number"> | null | undefined, stops: Pick<TurnStopsState, "game" | "turn" | "phases"> = useTurnStops.getState()): readonly Phase[] {
  if (!state) return [];
  return stops.game === (state.game_number ?? 1) && stops.turn === state.turn_number ? stops.phases : [];
}

/** The stops the engine should hold now: the saved ones, then this turn's one-turn stops. */
export function effectivePhaseStops(state: Pick<GameState, "turn_number" | "game_number"> | null | undefined): PhaseStop[] {
  const saved = usePreferencesStore.getState().phaseStops;
  const once = oneTurnPhases(state).map((phase): PhaseStop => ({ phase, scope: { OnlyTurn: { turn_number: state!.turn_number } } }));
  return [...saved, ...once];
}

/** Same stops in the same order; a one-turn stop's scope is an object, so it is compared by value. */
export function samePhaseStops(a: readonly PhaseStop[], b: readonly PhaseStop[]): boolean {
  return a.length === b.length
    && a.every((stop, index) => stop.phase === b[index]?.phase && JSON.stringify(stop.scope) === JSON.stringify(b[index]?.scope));
}
