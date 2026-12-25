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
import { type Fight, NO_FIGHT } from "./tableLayout.ts";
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
 * Who is fighting whom right now, for the board to stand them against each
 * other: the picks while you declare, else the engine's combat.
 */
export function useFight(): Fight {
  const canAct = useCanActForWaitingState();
  const waitingFor = useGameStore((s) => s.waitingFor);
  const combat = useGameStore((s) => s.gameState?.combat);
  const selectedAttackers = useUiStore((s) => s.selectedAttackers);
  const blockerAssignments = useUiStore((s) => s.blockerAssignments);
  return useMemo(() => {
    if (canAct && waitingFor?.type === "DeclareAttackers") {
      const valid = waitingFor.data.valid_attacker_ids ?? [];
      return { attackers: selectedAttackers.filter((id) => valid.includes(id)), blocks: [] };
    }
    if (!combat) return NO_FIGHT;
    const attackers = combat.attackers.map((a) => a.object_id);
    if (canAct && waitingFor?.type === "DeclareBlockers") return { attackers, blocks: blockerAssignmentPairs(blockerAssignments) };
    const blocks = Object.entries(combat.blocker_to_attacker ?? {})
      .flatMap(([blocker, blocked]) => blocked.map((attacker): [ObjectId, ObjectId] => [Number(blocker), attacker]));
    return { attackers, blocks };
  }, [canAct, waitingFor, combat, selectedAttackers, blockerAssignments]);
}

export interface CombatMarks {
  marks: CardMark[];
  /** Said on the card: only what its place in the fight can't show. */
  chip: string | null;
  /** What it attacks, blocks or is blocked by, in words, for its hover preview. */
  note: string | null;
}

/**
 * Combat marks for one permanent. Where a creature stands says what it attacks
 * or blocks (Battlefield places attackers in the middle with their blockers
 * against them), so a card only carries a label for what that can't show: a
 * planeswalker or battle under attack, one creature blocking two, a block whose
 * creature is gone, and the engine's requirements while someone declares.
 * During a declaration the candidates are outlined.
 */
export function useCombatMarks(): (id: ObjectId) => CombatMarks {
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
  const fight = useFight();

  return useCallback(
    (id) => {
      const marks: CardMark[] = [];
      let chip: string | null = null;
      let note: string | null = null;
      const combat = gameState?.combat;
      const playerName = (p: PlayerId) => (p === viewer ? "you" : names.get(p) ?? getPlayerDisplayName(p, viewer, "seat"));
      // Attackers a creature blocking several has tied together: they and all
      // their blockers stand as one group, so labels say who blocks whom.
      const tied = new Set(fight.blocks.filter(([b], i) => fight.blocks.some(([other], j) => i !== j && other === b)).map(([, a]) => a));
      /** The label and the preview line for an attacker going at `target`. */
      const attacking = (target: AttackTarget | null) => {
        const name = target ? targetName(gameState, target, viewer, playerName) : null;
        const number = attackerNumber(gameState, id);
        note = `${number ? `${number}. ` : ""}${name ? `Attacking ${name}.` : "Attacking."}`;
        const parts = [tied.has(id) ? number : "", target && target.type !== "Player" ? `Attacking ${name}` : ""].filter(Boolean);
        if (parts.length > 0) chip = parts.join(" · ");
      };
      const blocking = (blocked: readonly ObjectId[]) => {
        const list = blocked.map((a) => attackerName(gameState, a)).join(", ");
        note = `Blocks ${list}.`;
        if (blocked.some((a) => tied.has(a))) chip = `Blocks ${list}`;
      };

      // Declaring attackers.
      if (canAct && combatMode === "attackers" && waitingFor?.type === "DeclareAttackers") {
        const aiming = aimingAttacker != null && selectedAttackers.includes(aimingAttacker) ? aimingAttacker : null;
        if (selectedAttackers.includes(id)) {
          marks.push("atk");
          if (aiming === id) marks.push("pick");
          attacking(currentAttackTarget(gameState, id, attackAims));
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
        // An attacker already in has met its requirement.
        const rule = marks.includes("atk") ? null : waitingFor.data.attacker_constraints?.[String(id)];
        if (rule?.kind === "MustAttack") chip = "Must attack";
        if (rule?.kind === "CantAttack") chip = "Can't attack";
        return { marks, chip, note };
      }

      // Declaring blockers.
      if (canAct && combatMode === "blockers" && waitingFor?.type === "DeclareBlockers") {
        const blocks = blockerAssignments.get(id);
        const targets = waitingFor.data.valid_block_targets ?? {};
        if (blocks?.size) {
          marks.push("atk");
          blocking([...blocks]);
        }
        if (pendingBlocker === id) marks.push("pick");
        else if (pendingBlocker != null && (targets[pendingBlocker] ?? []).includes(id)) marks.push("tgt");
        else if (!blocks?.size && (waitingFor.data.valid_blocker_ids ?? []).includes(id) && (targets[id]?.length ?? 0) > 0) marks.push("can");
        const attacker = combat?.attackers.find((a) => a.object_id === id);
        if (attacker) {
          if (!marks.includes("tgt")) marks.push("atk");
          attacking(attacker.attack_target);
          // CR 509.1b: "can't be blocked except by N or more" (menace and the like).
          const need = waitingFor.data.block_requirements?.[String(id)]?.count ?? 0;
          if (need >= 2) chip = [chip, `Needs ${need} blockers`].filter(Boolean).join(" · ");
        }
        // CR 509.1b + CR 509.1c: restrictions and requirements the engine reports for this blocker.
        const rule = blocks?.size || attacker ? null : waitingFor.data.blocker_constraints?.[String(id)];
        if (rule?.kind === "MustBlock") chip = "Must block";
        if (rule?.kind === "CantBlock") chip = "Can't block";
        return { marks, chip, note };
      }

      // Combat under way.
      const attacker = combat?.attackers.find((a) => a.object_id === id);
      if (combat && attacker) {
        marks.push("atk");
        attacking(attacker.attack_target);
        const blockers = combat.blocker_assignments[String(id)] ?? [];
        if (blockers.length > 0) note = `${note} Blocked by ${blockers.map((b) => objectName(gameState, b)).join(", ")}.`;
        else if (attacker.blocked === true) {
          // CR 509.1h: it stays blocked when its blockers leave, which nothing beside it shows.
          chip = "Blocked";
          note = `${note} Blocked, though the blocker is gone.`;
        }
        return { marks, chip, note };
      }
      const blocked = combat?.blocker_to_attacker[String(id)];
      if (blocked?.length) {
        marks.push("atk");
        blocking(blocked);
      }
      return { marks, chip, note };
    },
    [canAct, combatMode, waitingFor, gameState, viewer, selectedAttackers, blockerAssignments, pendingBlocker, names, attackAims, aimingAttacker, aimingAll, fight],
  );
}
