import type { GameAction, ObjectId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { previewAutomaticManaPayment } from "../../game/manaPaymentPreview.ts";
import { getCanActForWaitingState, getPlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { collectObjectActions, resolveSingleActionDispatch } from "../../viewmodel/cardActionChoice.ts";
import { motionIntent } from "./motion/motionDirector.ts";
import { NO_IDS, useTableStore } from "./tableStore.ts";

type PlayPlan =
  | { kind: "dispatch"; action: GameAction }
  | { kind: "choose"; actions: GameAction[] };

/**
 * The same decision Phase's hand makes (PlayerHand.planPlay): a lone action
 * plays at once; several, or one that consumes the card (cycling, channel),
 * open Phase's ability chooser. Read at click time from the stores.
 */
function planPlay(objectId: ObjectId): PlayPlan | null {
  const store = useGameStore.getState();
  if (store.waitingFor?.type !== "Priority" || !getCanActForWaitingState()) return null;
  const obj = store.gameState?.objects[objectId];
  if (!obj) return null;
  const actions = collectObjectActions(store.legalActionsByObject, objectId);
  if (actions.length === 0) return null;
  const auto = resolveSingleActionDispatch(actions, obj);
  // A one-click land play from a card whose shown face is not a land plays
  // its other face (Disciple of Freyalise as Garden of Freyalise). In paper the
  // player says which face; ask instead of playing it silently.
  if (auto?.type === "PlayLand" && !obj.card_types.core_types.includes("Land")) {
    return { kind: "choose", actions };
  }
  return auto ? { kind: "dispatch", action: auto } : { kind: "choose", actions };
}

export function canPlayFromHand(objectId: ObjectId): boolean {
  return planPlay(objectId) != null;
}

/**
 * What the main button says for a picked-up card: "Play Watery Grave",
 * "Cast Spyglass Siren". A card with several ways to play (an adventure, a
 * modal land, cycling) says "Play"; the chooser asks which.
 */
export function playLabel(objectId: ObjectId): string | null {
  const plan = planPlay(objectId);
  const name = useGameStore.getState().gameState?.objects[objectId]?.name;
  if (!plan || !name) return null;
  const verb = plan.kind === "dispatch" && plan.action.type === "CastSpell" ? "Cast" : "Play";
  return `${verb} ${name}`;
}

/** Plays a hand card. Returns false when it has no legal play right now. */
export function playFromHand(objectId: ObjectId): boolean {
  const plan = planPlay(objectId);
  if (!plan) return false;
  const ui = useUiStore.getState();
  ui.dismissPreview();
  if (plan.kind === "dispatch") {
    motionIntent("play", objectId);
    void dispatchAction(plan.action);
  } else {
    ui.setPendingAbilityChoice({ objectId, actions: plan.actions });
  }
  return true;
}

/**
 * Asks the engine which lands auto-pay would tap for this card, for the hover
 * highlight. Resolves to null when there is no single cast to preview.
 */
export async function previewPayment(objectId: ObjectId): Promise<ObjectId[] | null> {
  const store = useGameStore.getState();
  const obj = store.gameState?.objects[objectId];
  if (!obj) return null;
  const action = resolveSingleActionDispatch(collectObjectActions(store.legalActionsByObject, objectId), obj);
  if (!action) return null;
  try {
    return await previewAutomaticManaPayment(action, getPlayerId());
  } catch {
    return null;
  }
}

/** Plays a picked-up or dropped card, and puts the hand back at rest. */
export function playLiftedCard(id: ObjectId): boolean {
  if (!playFromHand(id)) return false;
  const table = useTableStore.getState();
  table.lift(null);
  table.setPayIds(NO_IDS);
  return true;
}
