import type { AttackTarget, GameState, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import {
  attackTargetsForAttacker,
  getValidAttackTargets,
  getValidAttackTargetsByAttacker,
} from "../../utils/combat.ts";
import { useTableStore } from "./tableStore.ts";

/**
 * Declaring attackers on the team table: a click on a creature sends it at the
 * player, and when the engine offers more than one target (a planeswalker, a
 * battle, a second opponent), a click on another target right after sends it
 * there instead. No dialog. Every target comes from the engine's prompt.
 */

/** The targets the engine lets this attacker attack. */
export function attackerTargets(state: GameState | null, attacker: ObjectId): AttackTarget[] {
  return attackTargetsForAttacker(attacker, getValidAttackTargetsByAttacker(state), getValidAttackTargets(state));
}

/** Where an attacker goes when the player names nothing: the first player offered, else its first target. */
export function defaultAttackTarget(state: GameState | null, attacker: ObjectId): AttackTarget | null {
  const targets = attackerTargets(state, attacker);
  return targets.find((t) => t.type === "Player") ?? targets[0] ?? null;
}

export function sameAttackTarget(a: AttackTarget, b: AttackTarget): boolean {
  return a.type === b.type && a.data === b.data;
}

/** The target this attacker goes at now: the one the player aimed it at, if still offered, else the default. */
export function currentAttackTarget(
  state: GameState | null,
  attacker: ObjectId,
  aims: ReadonlyMap<ObjectId, AttackTarget>,
): AttackTarget | null {
  const aim = aims.get(attacker);
  if (aim && attackerTargets(state, attacker).some((t) => sameAttackTarget(t, aim))) return aim;
  return defaultAttackTarget(state, attacker);
}

/** The declaration to send, or null when some attacker has no target the engine offers. */
export function declaredAttacks(
  state: GameState | null,
  attackers: readonly ObjectId[],
  aims: ReadonlyMap<ObjectId, AttackTarget>,
): [ObjectId, AttackTarget][] | null {
  const attacks: [ObjectId, AttackTarget][] = [];
  for (const id of attackers) {
    const target = currentAttackTarget(state, id, aims);
    if (!target) return null;
    attacks.push([id, target]);
  }
  return attacks;
}

function waitingAttackers(): ObjectId[] | null {
  const waitingFor = useGameStore.getState().waitingFor;
  return waitingFor?.type === "DeclareAttackers" ? (waitingFor.data.valid_attacker_ids ?? []) : null;
}

/**
 * A click on a permanent while declaring attackers. An attacker not yet in
 * goes in (and, with a choice of targets, stays picked so the next click can
 * aim it); a click on the picked attacker takes it out; a click on another
 * attacker picks that one. A click on a planeswalker or battle aims the
 * picked attacker at it. Returns whether the click did anything.
 */
export function clickWhileDeclaringAttackers(objectId: ObjectId): boolean {
  const valid = waitingAttackers();
  if (!valid) return false;
  const state = useGameStore.getState().gameState;
  const ui = useUiStore.getState();
  const table = useTableStore.getState();
  if (valid.includes(objectId)) {
    const choices = attackerTargets(state, objectId).length;
    if (!ui.selectedAttackers.includes(objectId)) {
      ui.toggleAttacker(objectId);
      table.setAimingAttacker(choices > 1 ? objectId : null);
      return true;
    }
    if (table.aimingAttacker === objectId || choices <= 1) {
      ui.toggleAttacker(objectId);
      table.aimAttacker(objectId, null);
      table.setAimingAttacker(null);
      return true;
    }
    table.setAimingAttacker(objectId);
    return true;
  }
  const aiming = table.aimingAttacker;
  if (aiming == null) return false;
  const target = attackerTargets(state, aiming).find((t) => t.type !== "Player" && t.data === objectId);
  if (!target) return false;
  table.aimAttacker(aiming, target);
  table.setAimingAttacker(null);
  return true;
}

/** Whether the picked attacker could be aimed at this player. */
export function canAimAtPlayer(state: GameState | null, aiming: ObjectId | null, player: PlayerId): boolean {
  if (aiming == null) return false;
  return attackerTargets(state, aiming).some((t) => t.type === "Player" && t.data === player);
}

/** A click on a player's life total while an attacker is picked: send it at that player. */
export function aimAtPlayer(player: PlayerId): boolean {
  const state = useGameStore.getState().gameState;
  const table = useTableStore.getState();
  const aiming = table.aimingAttacker;
  if (!waitingAttackers() || !canAimAtPlayer(state, aiming, player) || aiming == null) return false;
  table.aimAttacker(aiming, { type: "Player", data: player });
  table.setAimingAttacker(null);
  return true;
}
