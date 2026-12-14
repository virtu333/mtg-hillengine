import { createContext, useContext } from "react";

import type { GameAction, GameState, WaitingFor } from "../../adapter/types.ts";
import { deriveActivationAffordances } from "../../viewmodel/cardActionChoice.ts";
import {
  getBattlefieldSacrificeChoice,
  getBoardChoiceView,
  getWaitingForObjectChoiceIds,
} from "../../viewmodel/gameStateView.ts";

export interface BoardInteractionState {
  activatableObjectIds: Set<number>;
  /** Attackers this defender's blockers may legally block: the union of the
   *  current `DeclareBlockers` prompt's `valid_block_targets` values
   *  (CR 509.1a; already seat-scoped by
   *  `combat.rs::get_valid_block_targets_for_player`).
   *  Empty outside a `DeclareBlockers` prompt. */
  blockableAttackerIds: Set<number>;
  boardChoiceObjectIds: Set<number>;
  committedAttackerIds: Set<number>;
  /** Per-permanent count of attackers targeting it (Planeswalker / Battle
   *  attack targets). Computed once in GameBoard; each card reads O(1). */
  incomingAttackerCounts: ReadonlyMap<number, number>;
  manaTappableObjectIds: Set<number>;
  selectableSacrificeObjectIds: Set<number>;
  selectableManaCostCreatureIds: Set<number>;
  /** Shared priority-pause decoration only; legal actions stay available. */
  showActivationRings: boolean;
  undoableTapObjectIds: Set<number>;
  validAttackerIds: Set<number>;
  validTargetObjectIds: Set<number>;
}

const EMPTY_SET = new Set<number>();
const EMPTY_MAP: ReadonlyMap<number, number> = new Map();

const EMPTY_STATE: BoardInteractionState = {
  activatableObjectIds: EMPTY_SET,
  blockableAttackerIds: EMPTY_SET,
  boardChoiceObjectIds: EMPTY_SET,
  committedAttackerIds: EMPTY_SET,
  incomingAttackerCounts: EMPTY_MAP,
  manaTappableObjectIds: EMPTY_SET,
  selectableSacrificeObjectIds: EMPTY_SET,
  selectableManaCostCreatureIds: EMPTY_SET,
  showActivationRings: true,
  undoableTapObjectIds: EMPTY_SET,
  validAttackerIds: EMPTY_SET,
  validTargetObjectIds: EMPTY_SET,
};

export const BoardInteractionContext =
  createContext<BoardInteractionState>(EMPTY_STATE);

export function useBoardInteractionState(): BoardInteractionState {
  return useContext(BoardInteractionContext);
}

/**
 * Which battlefield objects the current prompt makes clickable, and how. One
 * builder for every board that renders permanents (Phase's board and the team
 * table), so both offer exactly the same choices.
 */
export function buildBoardInteractionState(
  gameState: GameState | null,
  waitingFor: WaitingFor | null,
  legalActionsByObject: Record<string, GameAction[]>,
  canActForWaitingState: boolean,
  priorityPauseLit: boolean,
): BoardInteractionState {
  // THE single authority (viewmodel/cardActionChoice.ts). Computed BEFORE the
  // `!gameState?.objects` early return so both returns spread the same value and
  // no local shadow can exist: deleting the locals makes a stale shorthand key a
  // compile error (TS18004) instead of a silent board-wide regression.
  const affordances = deriveActivationAffordances(
    waitingFor,
    canActForWaitingState,
    legalActionsByObject,
    gameState?.objects,
  );
  const validTargetObjectIds = new Set<number>();
  const validAttackerIds = new Set<number>();
  const blockableAttackerIds = new Set<number>();
  const boardChoiceObjectIds = new Set<number>();
  const selectableSacrificeObjectIds = new Set<number>();
  const selectableManaCostCreatureIds = new Set<number>();
  const undoableTapObjectIds = new Set<number>();
  const committedAttackerIds = new Set<number>();
  const incomingAttackerCounts = new Map<number, number>();

  if (gameState?.combat?.attackers) {
    for (const attacker of gameState.combat.attackers) {
      committedAttackerIds.add(attacker.object_id);
      // Accumulate incoming-attack counts for permanent targets (Planeswalker,
      // Battle). Player targets are handled via HUD `underAttack` treatment.
      const t = attacker.attack_target;
      if (t.type === "Planeswalker" || t.type === "Battle") {
        incomingAttackerCounts.set(t.data, (incomingAttackerCounts.get(t.data) ?? 0) + 1);
      }
    }
  }

  // CR 605.3b: the engine publishes exactly the taps the live prompt lets
  // this viewer undo (`derived.undoable_mana_taps`), using the reducer's own
  // check — the prompt accepts `UntapLandForMana` and the tap's mana is still
  // in the pool — so the board never offers an undo the engine refuses.
  for (const objectId of gameState?.derived?.undoable_mana_taps ?? []) {
    undoableTapObjectIds.add(objectId);
  }

  if (waitingFor?.type === "DeclareAttackers") {
    for (const objectId of waitingFor.data.valid_attacker_ids ?? []) {
      validAttackerIds.add(objectId);
    }
  }

  // CR 509.1a: combat.rs::get_valid_block_targets_for_player keeps only
  // attackers this defender's blockers may legally block, so the union of
  // every value here is already seat-scoped — an attacker aimed at another
  // opponent never appears in this player's own DeclareBlockers prompt.
  if (waitingFor?.type === "DeclareBlockers") {
    for (const attackerIds of Object.values(waitingFor.data.valid_block_targets)) {
      for (const objectId of attackerIds) {
        blockableAttackerIds.add(objectId);
      }
    }
  }

  for (const objectId of getWaitingForObjectChoiceIds(waitingFor)) {
    validTargetObjectIds.add(objectId);
  }

  const sacrificeChoice = getBattlefieldSacrificeChoice(waitingFor);
  if (sacrificeChoice && canActForWaitingState) {
    for (const objectId of sacrificeChoice.objectIds) {
      selectableSacrificeObjectIds.add(objectId);
    }
  }

  const boardChoice = getBoardChoiceView(waitingFor, gameState?.objects, gameState?.allows_cancel_cast);
  if (boardChoice && canActForWaitingState) {
    for (const objectId of boardChoice.objectIds) {
      boardChoiceObjectIds.add(objectId);
    }
  }

  if (waitingFor?.type === "EquipTarget") {
    for (const objectId of waitingFor.data.valid_targets) {
      validTargetObjectIds.add(objectId);
    }
  }

  if (waitingFor?.type === "PayCost" && waitingFor.data.kind.type === "TapCreatures") {
    for (const objectId of waitingFor.data.choices) {
      selectableManaCostCreatureIds.add(objectId);
    }
  }

  if (!gameState?.objects) {
    return {
      ...affordances,
      blockableAttackerIds,
      boardChoiceObjectIds,
      committedAttackerIds,
      incomingAttackerCounts,
      selectableSacrificeObjectIds,
      selectableManaCostCreatureIds,
      showActivationRings: priorityPauseLit,
      undoableTapObjectIds,
      validAttackerIds,
      validTargetObjectIds,
    };
  }

  return {
    ...affordances,
    blockableAttackerIds,
    boardChoiceObjectIds,
    committedAttackerIds,
    incomingAttackerCounts,
    selectableSacrificeObjectIds,
    selectableManaCostCreatureIds,
    showActivationRings: priorityPauseLit,
    undoableTapObjectIds,
    validAttackerIds,
    validTargetObjectIds,
  };
}
