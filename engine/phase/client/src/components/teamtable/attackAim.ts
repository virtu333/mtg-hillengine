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

/** Every target at least one of `attackers` may attack, without repeats. */
export function attackChoices(state: GameState | null, attackers: readonly ObjectId[]): AttackTarget[] {
  const choices: AttackTarget[] = [];
  for (const id of attackers) {
    for (const target of attackerTargets(state, id)) {
      if (!choices.some((t) => sameAttackTarget(t, target))) choices.push(target);
    }
  }
  return choices;
}

/**
 * The prompt's attackers that have somewhere to go. The engine also offers a
 * creature it gives no target to (a "can't attack unless..." restriction) and
 * badges it, so Attack all leaves that one out.
 */
export function attackAllCandidates(state: GameState | null, valid: readonly ObjectId[]): ObjectId[] {
  return valid.filter((id) => attackerTargets(state, id).length > 0);
}

/**
 * Attack all, as in Arena: every creature the prompt offers attacks. When one
 * of them could go at a planeswalker or battle, the table then asks where they
 * all go, and the next click on one (or on a player) sends them there. Each
 * attacker can still be picked and aimed, or taken out, on its own after.
 */
export function attackWithAll(): void {
  const state = useGameStore.getState().gameState;
  const ready = attackAllCandidates(state, waitingAttackers() ?? []);
  if (ready.length === 0) return;
  const table = useTableStore.getState();
  useUiStore.getState().selectAllAttackers(ready);
  table.clearAttackAims();
  table.setAimingAll(attackChoices(state, ready).some((t) => t.type !== "Player"));
}

/** Sends every attacker that may attack `target` there; the rest keep their target. */
function aimAll(target: AttackTarget): boolean {
  const valid = waitingAttackers();
  if (!valid) return false;
  const state = useGameStore.getState().gameState;
  const table = useTableStore.getState();
  const attackers = useUiStore.getState().selectedAttackers.filter((id) => valid.includes(id));
  for (const id of attackers) {
    if (attackerTargets(state, id).some((t) => sameAttackTarget(t, target))) table.aimAttacker(id, target);
  }
  table.setAimingAll(false);
  return true;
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
  if (table.aimingAll) {
    if (!valid.includes(objectId)) {
      const attackers = ui.selectedAttackers.filter((id) => valid.includes(id));
      const target = attackChoices(state, attackers).find((t) => t.type !== "Player" && t.data === objectId);
      return target ? aimAll(target) : false;
    }
    // A click on an attacker goes back to choosing one at a time.
    table.setAimingAll(false);
  }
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

/**
 * Whether the picked attacker could be aimed at this player, or, while Attack
 * all asks where they go, whether any of `allAttackers` could.
 */
export function canAimAtPlayer(
  state: GameState | null,
  aiming: ObjectId | null,
  player: PlayerId,
  allAttackers: readonly ObjectId[] | null = null,
): boolean {
  const atPlayer = (t: AttackTarget) => t.type === "Player" && t.data === player;
  if (allAttackers) return attackChoices(state, allAttackers).some(atPlayer);
  if (aiming == null) return false;
  return attackerTargets(state, aiming).some(atPlayer);
}

/** A click on a player's life total while an attacker is picked: send it at that player. */
export function aimAtPlayer(player: PlayerId): boolean {
  const state = useGameStore.getState().gameState;
  const table = useTableStore.getState();
  if (table.aimingAll && waitingAttackers()) return aimAll({ type: "Player", data: player });
  const aiming = table.aimingAttacker;
  if (!waitingAttackers() || !canAimAtPlayer(state, aiming, player) || aiming == null) return false;
  table.aimAttacker(aiming, { type: "Player", data: player });
  table.setAimingAttacker(null);
  return true;
}
