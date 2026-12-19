import { create } from "zustand";

import type { GameState, Phase, PlayerId } from "../adapter/types.ts";

/**
 * mtg-hillengine fork: "keep passing until they act", the team table's held
 * pass (hold Space, or press and hold the main button).
 *
 * The client sends each pass itself, through the game loop's automatic pass,
 * so no engine request is involved: the engine's own Pass turn stops at the
 * player's stops and declares no attackers for them, and this run does
 * neither. It passes every window that comes to the player until one of:
 *
 * - "stack" run (started with something on the stack): the stack empties, or
 *   an object that was not on it at the start appears (a response, a trigger).
 * - "turn" run (started on an empty stack, "pass all"): an object the player
 *   doesn't control is on the stack (they acted), they attack (attackers
 *   declared since the run began: nothing goes on the stack, and the window
 *   after it is the last one before blocks), or the player's own next turn
 *   reaches its first main phase. It keeps passing through the rest of this
 *   turn and the opponent's turn while they do nothing (Dave, 2026-12-17), so
 *   the player is back for their own turn and for anything the opponent does.
 * - "always" run ("pass to end of turn, even if they act", MTGO's F6): the
 *   turn ends.
 * - "turn" or "always": a step the player marked for this turn alone (a
 *   one-turn stop, set on the step bar; Dave, 2026-12-17), other than the one
 *   the run started in. Their saved stops don't end a run: holding the pass
 *   is how to go past them.
 * - any: the game asks the player anything but priority (attackers,
 *   blockers, a target, a choice). A pass never answers those.
 *
 * A run belongs to one game: the game loop clears it when it stops.
 */
export type PassRunKind = "stack" | "turn" | "always";

interface PassRun {
  kind: PassRunKind;
  /** Turn the run started on: an "always" run ends with it. */
  turn: number;
  /** The run started in the steps before that turn's first main phase. */
  beforeMain: boolean;
  /** Stack ids when the run started: a "stack" run stops at any other. */
  stackIds: string[];
  /** The step it started in (`game:turn:phase`): a one-turn stop there is already met. */
  from: string;
  /** The attack on the table when the run started ("" for none): the player has seen that one. */
  attack: string;
}

/** The declared attack as the engine reports it: which turn, which attackers. "" when nobody attacks. */
function attackKey(state: GameState): string {
  const attackers = state.combat?.attackers ?? [];
  if (attackers.length === 0) return "";
  return `${state.game_number ?? 1}:${state.turn_number}:${attackers.map((a) => a.object_id).join(",")}`;
}

function stepKey(state: GameState): string {
  return `${state.game_number ?? 1}:${state.turn_number}:${state.phase}`;
}

/**
 * Whether `me` has a one-turn stop (an engine-held `OnlyTurn` stop) on this
 * step of this turn, at its opening window (nothing on the stack).
 */
export function oneTurnStopHere(state: GameState, me: PlayerId): boolean {
  if (state.stack.length > 0) return false;
  return (state.phase_stops?.[me] ?? []).some((stop) =>
    stop.phase === state.phase && typeof stop.scope === "object" && stop.scope.OnlyTurn.turn_number === state.turn_number);
}

interface PassRunState {
  run: PassRun | null;
  start: (kind: PassRunKind, state: GameState) => void;
  cancel: () => void;
}

/** The steps of a turn before its first main phase. */
const BEFORE_MAIN: ReadonlySet<Phase> = new Set<Phase>(["Untap", "Upkeep", "Draw"]);

export const usePassRun = create<PassRunState>((set) => ({
  run: null,
  start: (kind, state) =>
    set({
      run: {
        kind,
        turn: state.turn_number,
        beforeMain: BEFORE_MAIN.has(state.phase),
        stackIds: state.stack.map((entry) => String(entry.id)),
        from: stepKey(state),
        attack: attackKey(state),
      },
    }),
  cancel: () => set({ run: null }),
}));

/** The run a held pass starts in this state: the stack if it has anything, else the rest of the turn. */
export function passRunKindFor(state: GameState): PassRunKind {
  return state.stack.length > 0 ? "stack" : "turn";
}

/**
 * Whether `run` still covers this state for `me`. `decisionIsMine` is true when
 * the game asks `me` anything but priority. Pure: the caller ends the run.
 */
export function passRunCovers(run: PassRun, state: GameState, me: PlayerId, decisionIsMine: boolean): boolean {
  // The run never answers a decision: attackers, blockers, a target, a choice.
  if (decisionIsMine) return false;
  if (run.kind === "stack") {
    if (state.stack.length === 0) return false;
    const started = new Set(run.stackIds);
    return state.stack.every((entry) => started.has(String(entry.id)));
  }
  if (oneTurnStopHere(state, me) && stepKey(state) !== run.from) return false;
  if (run.kind === "always") return state.turn_number === run.turn;
  // The player's own turn, from its first main phase, unless the run started
  // in that turn's main phases or later: they play their turn.
  if (state.active_player === me && !BEFORE_MAIN.has(state.phase) && (state.turn_number !== run.turn || run.beforeMain)) {
    return false;
  }
  // Their attack is them acting, with nothing on the stack to show for it.
  // An attack already declared when the run began is one the player has seen.
  if (state.active_player !== me && attackKey(state) !== "" && attackKey(state) !== run.attack) return false;
  // Anything of theirs on the stack, on top or under the player's own trigger, means they acted.
  return state.stack.every((entry) => entry.controller === me);
}


/** Whether a run is going and covers this state's priority window for `me` (no decision pending). */
export function passRunCoversNow(state: GameState, me: PlayerId): boolean {
  const { run } = usePassRun.getState();
  return run != null && passRunCovers(run, state, me, false);
}

/**
 * Follows the live state: ends a run that no longer covers it. Returns whether
 * a run is still going, i.e. whether a priority window of `me`'s should be passed.
 */
export function followPassRun(state: GameState, me: PlayerId, decisionIsMine: boolean): boolean {
  const { run } = usePassRun.getState();
  if (!run) return false;
  if (!passRunCovers(run, state, me, decisionIsMine)) {
    usePassRun.setState({ run: null });
    return false;
  }
  // The attack the run began under is over once nobody attacks: a second
  // combat this turn is a new attack, even with the same attackers.
  if (run.attack !== "" && attackKey(state) === "") usePassRun.setState({ run: { ...run, attack: "" } });
  return true;
}

export function endPassRun(): void {
  if (usePassRun.getState().run) usePassRun.setState({ run: null });
}
