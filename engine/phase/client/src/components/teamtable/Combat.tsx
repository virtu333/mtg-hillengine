import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import type { AttackTarget, GameState, ObjectId, PlayerId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState, usePerspectivePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { getPlayerDisplayName, useMultiplayerStore } from "../../stores/multiplayerStore.ts";
import { blockerAssignmentPairs, useUiStore } from "../../stores/uiStore.ts";
import { getValidAttackTargets, getValidAttackTargetsByAttacker } from "../../utils/combat.ts";
import { AttackTargetPicker } from "../controls/AttackTargetPicker.tsx";
import { attackAllCandidates, attackChoices, attackerTargets, attackWithAll, currentAttackTarget, declaredAttacks, sameAttackTarget } from "./attackAim.ts";
import type { CardMark } from "./TableCard.tsx";
import { useTableStore } from "./tableStore.ts";

/**
 * "No attacks" / "No blocks" ignore a click this soon after their prompt
 * arrived: a second click on Pass "to be sure" would otherwise skip combat.
 */
export const EMPTY_DECLARATION_SETTLE_MS = 800;

/** What the table shows while the viewer declares attackers or blockers. */
export interface CombatPrompt {
  /** Which declaration the button makes, for the main button's settle guard. */
  kind: "attackers" | "blockers";
  prompt: string;
  preview: string | null;
  /** `settling`: the button would send an empty declaration a click can't send yet (EMPTY_DECLARATION_SETTLE_MS). */
  button: { text: string; onClick: () => void; settling?: boolean };
  /** A second button beside the main one (Attack all). */
  side: { text: string; onClick: () => void } | null;
  menu: { text: string; onClick: () => void }[];
}


function objectName(state: GameState | null, id: ObjectId): string {
  return state?.objects[id]?.name ?? "it";
}

/**
 * "#2" when another attacker has the same name, else "". Attackers that look
 * alike (three Llanowar Elves, Offspring tokens) are numbered in declaration
 * order so a blocker's "Blocks Llanowar Elves #2" points at one of them.
 */
export function attackerNumber(state: GameState | null, id: ObjectId): string {
  const attackers = state?.combat?.attackers ?? [];
  const name = state?.objects[id]?.name;
  if (name == null) return "";
  const same = attackers.filter((a) => state?.objects[a.object_id]?.name === name);
  if (same.length < 2) return "";
  const index = same.findIndex((a) => a.object_id === id);
  return index < 0 ? "" : `#${index + 1}`;
}

function attackerName(state: GameState | null, id: ObjectId): string {
  const number = attackerNumber(state, id);
  return number ? `${objectName(state, id)} ${number}` : objectName(state, id);
}

function targetName(state: GameState | null, target: AttackTarget, viewer: PlayerId, names: (p: PlayerId) => string): string {
  if (target.type === "Player") return target.data === viewer ? "you" : names(target.data);
  return objectName(state, target.data);
}

/**
 * Drives attack and block declarations on the table. Mounted once by the
 * table: it puts the board into Phase's combat selection mode (so clicks on
 * creatures select attackers or blockers), handles blocker clicks, and
 * returns the prompt, the button and the menu for the action corner.
 * Legality is the engine's: valid attackers, blockers and each blocker's
 * attackers come from the prompt, and the engine checks the declaration.
 */
export function useTableCombat(): { prompt: CombatPrompt | null; picker: React.ReactNode } {
  const canAct = useCanActForWaitingState();
  const waitingFor = useGameStore((s) => s.waitingFor);
  const gameState = useGameStore((s) => s.gameState);
  const selectedAttackers = useUiStore((s) => s.selectedAttackers);
  const blockerAssignments = useUiStore((s) => s.blockerAssignments);
  const pendingBlocker = useUiStore((s) => s.pendingBlocker);
  const [pickerOpen, setPickerOpen] = useState(false);
  const confirmRef = useRef<HTMLButtonElement>(null);

  const mode = !canAct
    ? null
    : waitingFor?.type === "DeclareAttackers"
      ? "attackers"
      : waitingFor?.type === "DeclareBlockers"
        ? "blockers"
        : null;

  // "No attacks" / "No blocks" send on one click, as in Arena; a two-click
  // confirm here looked like a frozen game to new players. A click meant for
  // the Pass that was there a moment ago is dropped: the second half of a
  // double click by the decision input guard (game/decisionInputGuard.ts), a
  // later one by EMPTY_DECLARATION_SETTLE_MS from the prompt's arrival. Space
  // passes and never presses this button (useKeyboardShortcuts).
  const promptKey = mode && waitingFor ? JSON.stringify(waitingFor) : "";
  // A prompt showing when the table mounts (a reload) had no Pass click before it.
  const promptAt = useRef(Number.NEGATIVE_INFINITY);
  const seenPrompt = useRef(promptKey);
  // While a click is still ignored, the button shows it (dimmed) rather than
  // looking ready and doing nothing. A layout effect, so the new prompt's
  // first paint is already dimmed.
  const [settling, setSettling] = useState(false);
  useLayoutEffect(() => {
    if (seenPrompt.current !== promptKey) {
      seenPrompt.current = promptKey;
      promptAt.current = performance.now();
    }
    const left = EMPTY_DECLARATION_SETTLE_MS - (performance.now() - promptAt.current);
    if (!promptKey || !(left > 0)) {
      setSettling(false);
      return;
    }
    setSettling(true);
    const timer = setTimeout(() => setSettling(false), left);
    return () => clearTimeout(timer);
  }, [promptKey]);
  const settled = () => performance.now() - promptAt.current >= EMPTY_DECLARATION_SETTLE_MS;

  // Enter and leave Phase's combat selection mode with the prompt.
  useEffect(() => {
    if (!mode) return;
    const ui = useUiStore.getState();
    ui.setCombatMode(mode);
    return () => {
      useUiStore.getState().clearCombatSelection();
      useTableStore.getState().clearAttackAims();
    };
  }, [mode]);
  const attackAims = useTableStore((s) => s.attackAims);
  const aimingAttacker = useTableStore((s) => s.aimingAttacker);
  const aimingAll = useTableStore((s) => s.aimingAll);
  const names = useMultiplayerStore((s) => s.playerNames);
  const viewer = usePerspectivePlayerId();

  // An aim lasts only while its attacker stays in: taken out any way (its own
  // click, Clear attackers, Phase's controls), it goes back to attacking the
  // player when picked again.
  useEffect(() => {
    const table = useTableStore.getState();
    const dropped = [...table.attackAims.keys()].filter((id) => !selectedAttackers.includes(id));
    for (const id of dropped) table.aimAttacker(id, null);
    if (table.aimingAttacker != null && !selectedAttackers.includes(table.aimingAttacker)) table.setAimingAttacker(null);
    // Attack all's question goes with the attackers it asked about.
    if (table.aimingAll && selectedAttackers.length === 0) table.setAimingAll(false);
  }, [selectedAttackers]);

  // Esc stops choosing where attackers go (Attack all's question, or one
  // attacker's redirect); they keep attacking what they were aimed at. An
  // open panel, card detail, dialog or text field takes Esc first.
  const choosingTarget = aimingAll || aimingAttacker != null;
  useEffect(() => {
    if (!choosingTarget) return;
    const onKey = (e: KeyboardEvent) => {
      const table = useTableStore.getState();
      if (e.key !== "Escape" || e.defaultPrevented || table.openPanel || table.detailId != null) return;
      const target = e.target instanceof Element ? e.target : null;
      const typing = target != null && (target.matches("input, textarea, select") || (target instanceof HTMLElement && target.isContentEditable));
      if (typing || document.querySelector("dialog[open], [role=dialog], [role=alertdialog]")) return;
      e.preventDefault();
      e.stopPropagation();
      table.setAimingAll(false);
      table.setAimingAttacker(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [choosingTarget]);

  // A new blockers prompt drops a half-made pick from the last one. The same
  // prompt sent again (the opponent changed a stop) keeps it: by content.
  const blockerPrompt = waitingFor?.type === "DeclareBlockers" ? waitingFor : null;
  const blockerPromptKey = mode === "blockers" ? promptKey : "";
  useEffect(() => {
    useUiStore.getState().setPendingBlocker(null);
  }, [blockerPromptKey]);

  const validBlockerIds = useMemo(
    () => (blockerPrompt ? (blockerPrompt.data.valid_blocker_ids ?? []) : []),
    [blockerPrompt],
  );
  const validBlockTargets = useMemo(
    () => (blockerPrompt ? (blockerPrompt.data.valid_block_targets ?? {}) : {}),
    [blockerPrompt],
  );

  const blockCapacities = blockerPrompt?.data.block_capacities;

  // Blockers: click one of yours, then the attacker it blocks. Clicking a
  // blocker that already blocks all it can takes its blocks back; one that
  // can block another creature (CR 509.1a) is picked up again for its next
  // attacker, and clicking an attacker it blocks takes that one block back.
  const onBlockerClick = useCallback(
    (id: ObjectId) => {
      const ui = useUiStore.getState();
      if (validBlockerIds.includes(id) && (validBlockTargets[id]?.length ?? 0) > 0) {
        const blocks = ui.blockerAssignments.get(id)?.size ?? 0;
        const capacity = blockCapacities?.[String(id)];
        const roomForMore = capacity === null || (capacity ?? 1) > blocks;
        if (blocks > 0 && !roomForMore) {
          ui.removeBlockerAssignment(id);
          ui.setPendingBlocker(null);
          return;
        }
        ui.setPendingBlocker(ui.pendingBlocker === id ? null : id);
        return;
      }
      const blocker = ui.pendingBlocker;
      if (blocker != null && (validBlockTargets[blocker] ?? []).includes(id)) {
        if (ui.blockerAssignments.get(blocker)?.has(id)) ui.removeBlockerAssignment(blocker, id);
        else ui.assignBlocker(blocker, id);
        ui.setPendingBlocker(null);
      }
    },
    [validBlockerIds, validBlockTargets, blockCapacities],
  );

  useEffect(() => {
    if (mode !== "blockers") return;
    useUiStore.getState().setCombatClickHandler(onBlockerClick);
    return () => useUiStore.getState().setCombatClickHandler(null);
  }, [mode, onBlockerClick]);

  useEffect(() => {
    if (mode !== "attackers") setPickerOpen(false);
  }, [mode]);

  const attackPreview = useMemo(() => {
    const previews = gameState?.derived?.unblocked_attack_previews;
    if (!previews || selectedAttackers.length === 0) return null;
    let damage = 0;
    for (const id of selectedAttackers) damage += previews[String(id)]?.damage ?? 0;
    return damage > 0 ? `${damage} damage if unblocked` : null;
  }, [gameState, selectedAttackers]);

  let prompt: CombatPrompt | null = null;
  if (mode === "attackers" && waitingFor?.type === "DeclareAttackers") {
    const valid = waitingFor.data.valid_attacker_ids ?? [];
    // Only attackers this prompt offers: a pick kept from an earlier prompt is not sent.
    const chosen = selectedAttackers.filter((id) => valid.includes(id));
    const n = chosen.length;
    // The picked attacker: where it goes, and what else it could go at.
    const playerName = (p: PlayerId) => (p === viewer ? "you" : names.get(p) ?? getPlayerDisplayName(p, viewer, "seat"));
    const aimed = aimingAttacker != null && selectedAttackers.includes(aimingAttacker) ? aimingAttacker : null;
    const aimedAt = aimed != null ? currentAttackTarget(gameState, aimed, attackAims) : null;
    const others = aimed != null && aimedAt
      ? attackerTargets(gameState, aimed).filter((t) => !sameAttackTarget(t, aimedAt)).map((t) => targetName(gameState, t, viewer, playerName))
      : [];
    // After Attack all, with a planeswalker or battle out: where do they all go?
    const allChoices = aimingAll && n > 0 ? attackChoices(gameState, chosen).map((t) => targetName(gameState, t, viewer, playerName)) : [];
    prompt = {
      kind: "attackers",
      prompt: allChoices.length
        ? "Choose what they attack"
        : aimed != null && aimedAt ? `${objectName(gameState, aimed)} attacks ${targetName(gameState, aimedAt, viewer, playerName)}` : "Choose attackers",
      preview: allChoices.length
        ? `click ${allChoices.join(" or ")}`
        : aimed != null && others.length ? `click ${others.join(" or ")} to switch` : attackPreview,
      button: {
        text: n ? `Attack with ${n}` : "No attacks",
        settling: settling && n === 0,
        onClick: () => {
          if (n === 0) {
            if (settled()) void dispatchAction({ type: "DeclareAttackers", data: { attacks: [] } });
            return;
          }
          // Each attacker goes at the target it was aimed at, else the player.
          // Only an attacker the engine offers no target for opens Phase's picker.
          const state = useGameStore.getState().gameState;
          const attacks = declaredAttacks(state, chosen, useTableStore.getState().attackAims);
          if (attacks == null) {
            // The picker hands focus back to the button that opened it.
            confirmRef.current = document.querySelector<HTMLButtonElement>("[data-main-button]");
            setPickerOpen(true);
            return;
          }
          useTableStore.getState().clearAttackAims();
          void dispatchAction({ type: "DeclareAttackers", data: { attacks } });
        },
      },
      side: attackAllCandidates(gameState, valid).some((id) => !chosen.includes(id)) ? { text: "Attack all", onClick: attackWithAll } : null,
      menu: n > 0 ? [{ text: "Clear attackers", onClick: () => useUiStore.getState().selectAllAttackers([]) }] : [],
    };
  } else if (mode === "blockers") {
    // Only blocks this prompt allows: an assignment kept from an earlier
    // prompt (a creature that can no longer block) is not sent.
    const pairs = blockerAssignmentPairs(blockerAssignments)
      .filter(([blocker, attacker]) => validBlockerIds.includes(blocker) && (validBlockTargets[blocker] ?? []).includes(attacker));
    prompt = {
      kind: "blockers",
      prompt: pendingBlocker != null ? `Now choose what ${objectName(gameState, pendingBlocker)} blocks` : "Choose blockers",
      preview: null,
      side: null,
      button: {
        // A blocker picked but not yet given its attacker: the button takes the
        // pick back rather than sending the blocks without it.
        text: pendingBlocker != null ? "Cancel" : pairs.length ? "Block" : "No blocks",
        settling: settling && pendingBlocker == null && pairs.length === 0,
        onClick: () => {
          if (useUiStore.getState().pendingBlocker != null) {
            useUiStore.getState().setPendingBlocker(null);
          } else if (pairs.length) {
            void dispatchAction({ type: "DeclareBlockers", data: { assignments: pairs } });
          } else if (settled()) {
            void dispatchAction({ type: "DeclareBlockers", data: { assignments: [] } });
          }
        },
      },
      menu: pairs.length
        ? [{ text: "Clear blocks", onClick: () => {
          const ui = useUiStore.getState();
          for (const blocker of Array.from(ui.blockerAssignments.keys())) ui.removeBlockerAssignment(blocker);
          ui.setPendingBlocker(null);
        } }]
        : [],
    };
  }

  const picker = pickerOpen && mode === "attackers" ? (
    <AttackTargetPicker
      validTargets={getValidAttackTargets(gameState)}
      validTargetsByAttacker={getValidAttackTargetsByAttacker(gameState)}
      selectedAttackers={waitingFor?.type === "DeclareAttackers" ? selectedAttackers.filter((id) => (waitingFor.data.valid_attacker_ids ?? []).includes(id)) : []}
      openerRef={confirmRef}
      onConfirm={(attacks) => {
        setPickerOpen(false);
        void dispatchAction({ type: "DeclareAttackers", data: { attacks } });
      }}
      onCancel={() => setPickerOpen(false)}
    />
  ) : null;

  return { prompt, picker };
}

/**
 * Combat marks for one permanent: attackers and blockers slide toward the
 * middle of the table with an orange ring, and say what they attack or block
 * when that isn't obvious. During a declaration the candidates are outlined.
 */
export function useCombatMarks(): (id: ObjectId, near: boolean) => { marks: CardMark[]; chip: string | null } {
  const canAct = useCanActForWaitingState();
  const waitingFor = useGameStore((s) => s.waitingFor);
  const gameState = useGameStore((s) => s.gameState);
  const viewer = usePerspectivePlayerId();
  const combatMode = useUiStore((s) => s.combatMode);
  const selectedAttackers = useUiStore((s) => s.selectedAttackers);
  const blockerAssignments = useUiStore((s) => s.blockerAssignments);
  const pendingBlocker = useUiStore((s) => s.pendingBlocker);
  const names = useMultiplayerStore((s) => s.playerNames);
  const attackAims = useTableStore((s) => s.attackAims);
  const aimingAttacker = useTableStore((s) => s.aimingAttacker);
  const aimingAll = useTableStore((s) => s.aimingAll);

  return useCallback(
    (id, near) => {
      const marks: CardMark[] = [];
      let chip: string | null = null;
      const toward: CardMark = near ? "up" : "down";
      const combat = gameState?.combat;
      const playerName = (p: PlayerId) => (p === viewer ? "you" : names.get(p) ?? getPlayerDisplayName(p, viewer, "seat"));

      // Declaring attackers.
      if (canAct && combatMode === "attackers" && waitingFor?.type === "DeclareAttackers") {
        const aiming = aimingAttacker != null && selectedAttackers.includes(aimingAttacker) ? aimingAttacker : null;
        if (selectedAttackers.includes(id)) {
          marks.push("atk", toward);
          if (aiming === id) marks.push("pick");
          const target = currentAttackTarget(gameState, id, attackAims);
          chip = target && target.type !== "Player" ? `Attacking ${targetName(gameState, target, viewer, playerName)}` : "Attacking";
        } else if ((waitingFor.data.valid_attacker_ids ?? []).includes(id)) {
          marks.push("can");
        } else if (aiming != null && attackerTargets(gameState, aiming).some((t) => t.type !== "Player" && t.data === id)) {
          // A planeswalker or battle the picked attacker could go at instead.
          marks.push("tgt");
        } else if (aimingAll && attackChoices(gameState, selectedAttackers).some((t) => t.type !== "Player" && t.data === id)) {
          // After Attack all: a planeswalker or battle they could all go at.
          marks.push("tgt");
        }
        // CR 508.1c + CR 508.1d: restrictions and requirements the engine reports for this creature.
        const rule = waitingFor.data.attacker_constraints?.[String(id)];
        if (!chip && rule?.kind === "MustAttack") chip = "Must attack";
        if (!chip && rule?.kind === "CantAttack") chip = "Can't attack";
        return { marks, chip };
      }

      // Declaring blockers.
      if (canAct && combatMode === "blockers" && waitingFor?.type === "DeclareBlockers") {
        const blocks = blockerAssignments.get(id);
        const targets = waitingFor.data.valid_block_targets ?? {};
        if (blocks?.size) {
          marks.push("atk", toward);
          chip = `Blocks ${Array.from(blocks).map((a) => attackerName(gameState, a)).join(", ")}`;
        } else if (pendingBlocker === id) {
          marks.push("pick");
        } else if (pendingBlocker != null && (targets[pendingBlocker] ?? []).includes(id)) {
          marks.push("tgt");
        } else if ((waitingFor.data.valid_blocker_ids ?? []).includes(id) && (targets[id]?.length ?? 0) > 0) {
          marks.push("can");
        }
        const attacker = combat?.attackers.find((a) => a.object_id === id);
        if (attacker) {
          if (!marks.includes("tgt")) marks.push("atk");
          marks.push(toward);
          const need = waitingFor.data.block_requirements?.[String(id)]?.count ?? 0;
          // CR 509.1b: "can't be blocked except by N or more" (menace and the like).
          // The chip always names what it attacks: the table draws no arrows.
          const number = attackerNumber(gameState, id);
          const at = targetName(gameState, attacker.attack_target, viewer, playerName);
          const what = need >= 2
            ? `${number ? `${number} ` : ""}→ ${at} · Needs ${need} blockers`
            : `${number ? `${number} · ` : ""}Attacking ${at}`;
          chip = chip ?? what;
        }
        // CR 509.1b + CR 509.1c: restrictions and requirements the engine reports for this blocker.
        const rule = waitingFor.data.blocker_constraints?.[String(id)];
        if (!chip && rule?.kind === "MustBlock") chip = "Must block";
        if (!chip && rule?.kind === "CantBlock") chip = "Can't block";
        return { marks, chip };
      }

      // Combat under way.
      if (!combat) return { marks, chip };
      const attacker = combat.attackers.find((a) => a.object_id === id);
      if (attacker) {
        marks.push("atk", toward);
        // The engine's flag, not the blocker list: a blocked attacker stays blocked when its blockers leave (CR 509.1h).
        const blockers = combat.blocker_assignments[String(id)] ?? [];
        const blocked = attacker.blocked === true || blockers.length > 0;
        const number = attackerNumber(gameState, id);
        let what: string | null = null;
        if (blocked) what = blockers.length > 0 ? `Blocked by ${blockers.map((b) => objectName(gameState, b)).join(", ")}` : "Blocked";
        else if (attacker.attack_target.type !== "Player") what = `Attacking ${targetName(gameState, attacker.attack_target, viewer, playerName)}`;
        chip = number ? (what ? `${number} · ${what}` : number) : what;
        return { marks, chip };
      }
      const blocking = combat.blocker_to_attacker[String(id)];
      if (blocking?.length) {
        marks.push("atk", toward);
        chip = `Blocks ${blocking.map((a) => attackerName(gameState, a)).join(", ")}`;
      }
      return { marks, chip };
    },
    [canAct, combatMode, waitingFor, gameState, viewer, selectedAttackers, blockerAssignments, pendingBlocker, names, attackAims, aimingAttacker, aimingAll],
  );
}
