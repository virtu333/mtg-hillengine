import type { ObjectId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { getCanActForWaitingState, getPlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { collectObjectActions, resolveObjectActivation } from "../../viewmodel/cardActionChoice.ts";
import {
  boardChoiceMaxSelection,
  buildBoardChoiceAction,
  getBoardChoiceView,
  isBoardChoiceImmediate,
} from "../../viewmodel/gameStateView.ts";
import { buildBoardInteractionState } from "../board/BoardInteractionContext.tsx";
import { clickWhileDeclaringAttackers } from "./attackAim.ts";
import { motionIntent } from "./motion/motionDirector.ts";

/** What a click on a battlefield permanent would do right now. */
export type ObjectClickIntent =
  | "board-choice"
  | "cost-creature"
  | "attacker"
  | "blocker"
  | "equip-target"
  | "target"
  | "activate"
  | "untap"
  | "attachment"
  | "inspect";

/**
 * Resolves and performs a click on a battlefield permanent, in the same order
 * as Phase's own board (PermanentCard.handleClick), so the team table offers
 * exactly the choices Phase's board does. Everything is read from the stores
 * at click time, so a click acts on the prompt that is current when it lands,
 * never on the one that was showing when the pointer went down.
 */
export function clickObject(objectId: ObjectId): ObjectClickIntent {
  const store = useGameStore.getState();
  const ui = useUiStore.getState();
  const { gameState, waitingFor, legalActionsByObject } = store;
  const obj = gameState?.objects[objectId];
  if (!gameState || !obj) return "inspect";
  const canAct = getCanActForWaitingState();
  const playerId = getPlayerId();
  const board = buildBoardInteractionState(gameState, waitingFor, legalActionsByObject, canAct, true);

  const boardChoice = canAct ? getBoardChoiceView(waitingFor, gameState.objects, gameState.allows_cancel_cast) : null;
  if (boardChoice && board.boardChoiceObjectIds.has(objectId)) {
    if (isBoardChoiceImmediate(boardChoice)) {
      dispatchAction(buildBoardChoiceAction(boardChoice, [objectId]));
    } else {
      const selected = ui.selectedCardIds.filter((id) => boardChoice.objectIds.includes(id));
      const max = boardChoiceMaxSelection(boardChoice);
      if (selected.includes(objectId) || max == null || selected.length < max) {
        ui.toggleSelectedCard(objectId);
      }
    }
    return "board-choice";
  }

  const tapCreatures =
    waitingFor?.type === "PayCost"
    && waitingFor.data.kind.type === "TapCreatures"
    && waitingFor.data.player === playerId
      ? waitingFor.data
      : null;
  if (tapCreatures && board.selectableManaCostCreatureIds.has(objectId)) {
    if (ui.selectedCardIds.includes(objectId) || ui.selectedCardIds.length < tapCreatures.count) {
      ui.toggleSelectedCard(objectId);
    }
    return "cost-creature";
  }

  if (ui.combatMode === "attackers" && waitingFor?.type === "DeclareAttackers") {
    // A click sends a creature at the player; with a planeswalker or battle
    // to attack, a click on it right after aims the picked attacker there.
    clickWhileDeclaringAttackers(objectId);
    return "attacker";
  }
  if (ui.combatMode === "blockers" && waitingFor?.type === "DeclareBlockers" && ui.combatClickHandler) {
    ui.combatClickHandler(objectId);
    return "blocker";
  }

  if (
    waitingFor?.type === "EquipTarget"
    && waitingFor.data.player === playerId
    && waitingFor.data.valid_targets.includes(objectId)
  ) {
    dispatchAction({
      type: "Equip",
      data: { equipment_id: waitingFor.data.equipment_id, target_id: objectId },
    });
    return "equip-target";
  }

  if (board.validTargetObjectIds.has(objectId)) {
    dispatchAction({ type: "ChooseTarget", data: { target: { Object: objectId } } });
    return "target";
  }

  if (board.activatableObjectIds.has(objectId) || board.manaTappableObjectIds.has(objectId)) {
    const verdict = resolveObjectActivation(
      collectObjectActions(legalActionsByObject, objectId),
      obj,
      board,
      objectId,
    );
    switch (verdict.kind) {
      case "dispatch":
        if (verdict.action.type === "TapLandForMana") motionIntent("tap", objectId);
        dispatchAction(verdict.action);
        break;
      case "choose":
        ui.setPendingAbilityChoice({ objectId, actions: verdict.actions });
        break;
      case "none":
        break;
      default: {
        const _exhaustive: never = verdict;
        return _exhaustive;
      }
    }
    return "activate";
  }

  if (board.undoableTapObjectIds.has(objectId)) {
    dispatchAction({ type: "UntapLandForMana", data: { object_id: objectId } });
    return "untap";
  }

  if (
    obj.attachments.some(
      (id) => board.activatableObjectIds.has(id) || board.manaTappableObjectIds.has(id) || board.validTargetObjectIds.has(id),
    )
  ) {
    ui.dismissPreview();
    ui.setAttachmentFanHost(objectId);
    return "attachment";
  }

  return "inspect";
}
