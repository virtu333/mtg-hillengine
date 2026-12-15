import { useEffect, useRef } from "react";

import { dispatchAction } from "../../game/dispatch.ts";
import { dispatchPassTurn } from "../../game/passTurnRequest.ts";
import { togglePriorityHold, usePriorityHold } from "../../game/priorityHold.ts";
import { useCanActForWaitingState, usePlayerId } from "../../hooks/usePlayerId.ts";
import { useStateDisplay } from "../../hooks/useStateDisplay.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../stores/multiplayerStore.ts";
import { holdsFullControl, usePreferencesStore } from "../../stores/preferencesStore.ts";
import { isPassWithheld } from "../../viewmodel/passAdmission.ts";
import { ActionButton } from "../board/ActionButton.tsx";
import type { CombatPrompt } from "./Combat.tsx";
import { playLabel, playLiftedCard } from "./handPlay.ts";
import { passLabel } from "./passLabel.ts";
import { priorityWindowKey, useTableStore } from "./tableStore.ts";

/**
 * Full control is a per-turn switch on this table: turning it on remembers
 * the mode it replaced and the turn it was turned on in, and any other turn
 * (the next one, a new game, the same game in a new tab) puts that mode back.
 * The record lives in local storage, as the mode itself does, so a reload or
 * a new tab still knows it.
 */
type PassingMode = ReturnType<typeof usePreferencesStore.getState>["priorityPassingMode"];
const BEFORE_FULL_CONTROL_KEY = "hill-table-mode-before-full-control";

interface ModeBefore {
  mode: PassingMode;
  /** Game, game of the match and turn when full control was turned on. */
  turnKey: string;
}

function currentTurnKey(): string | null {
  const { gameId, gameState } = useGameStore.getState();
  if (!gameState) return null;
  return `${gameId ?? ""}:${gameState.game_number ?? 1}:${gameState.turn_number}`;
}

function readModeBefore(): ModeBefore | null {
  try {
    const raw = localStorage.getItem(BEFORE_FULL_CONTROL_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<ModeBefore>;
    return typeof parsed.mode === "string" ? { mode: parsed.mode, turnKey: String(parsed.turnKey ?? "") } : null;
  } catch {
    return null;
  }
}
function writeModeBefore(before: ModeBefore | null): void {
  try {
    if (before) localStorage.setItem(BEFORE_FULL_CONTROL_KEY, JSON.stringify(before));
    else localStorage.removeItem(BEFORE_FULL_CONTROL_KEY);
  } catch {
    // Storage blocked: the mode can't be put back after a reload.
  }
}

export function setFullControl(on: boolean): void {
  const prefs = usePreferencesStore.getState();
  if (on) {
    if (!holdsFullControl(prefs)) writeModeBefore({ mode: prefs.priorityPassingMode, turnKey: currentTurnKey() ?? "" });
    prefs.setPriorityPassingMode("FullControl");
  } else {
    prefs.setPriorityPassingMode(readModeBefore()?.mode ?? "Standard");
    writeModeBefore(null);
  }
}

/**
 * Ends the full control this table turned on once the table shows another
 * turn: the next turn, a new game of the match, a new game, or a table opened
 * later. Full control set in Settings is left alone: only the table's own
 * switch remembers a mode to go back to.
 */
export function useFullControlPerTurn(): void {
  const turnKey = useGameStore((s) => (s.gameState ? `${s.gameId ?? ""}:${s.gameState.game_number ?? 1}:${s.gameState.turn_number}` : null));
  useEffect(() => {
    if (turnKey == null) return;
    const before = readModeBefore();
    if (!before || before.turnKey === turnKey) return;
    if (holdsFullControl(usePreferencesStore.getState())) setFullControl(false);
    else writeModeBefore(null);
  }, [turnKey]);
}

/** A click this soon after the main button changed what it does, or what it answers, is dropped. */
export const BUTTON_SETTLE_MS = 400;

/**
 * The one big button. Its meaning changes in place (Pass becomes No blocks
 * when both players pass, Pass becomes Resolve when the opponent casts), so a
 * click that lands just after the change is dropped rather than sent as the
 * new action. `kind` names what the button does: a count going up ("Attack
 * with 1" to "Attack with 2") is the same kind and is not held back. A new
 * prompt under an unchanged kind restarts the wait too: Resolve on one spell
 * becomes Resolve on the next one when the opponent passes straight back,
 * and a quick second click must not pass on that one too. The prompt is the
 * store's `waitingFor` object, which every engine commit replaces, so two
 * identical priority windows in a row still count as two.
 */
function MainButton({ text, kind, go, onClick, disabled, settling = false }: { text: string; kind: string; go: boolean; onClick?: () => void; disabled: boolean; settling?: boolean }) {
  const prompt = useGameStore((s) => s.waitingFor);
  const changedAt = useRef(0);
  useEffect(() => {
    changedAt.current = performance.now();
  }, [kind, prompt]);
  return (
    <button
      type="button"
      className={`tt-btn ${go ? "tt-go" : "tt-idle"}${settling ? " tt-settling" : ""}`}
      data-main-button=""
      onClick={(event) => {
        // The second click of a double-click never acts: after a cast or a
        // pass the button already means something else.
        if (event.detail > 1) return;
        if (performance.now() - changedAt.current < BUTTON_SETTLE_MS) return;
        onClick?.();
      }}
      disabled={disabled || settling}
    >
      {text}
    </button>
  );
}

interface ActionCornerProps {
  opponentName: string;
  /** Set while the viewer declares attackers or blockers. */
  combat: CombatPrompt | null;
}

/**
 * Bottom right: one button that says what it does, and a small arrow for the
 * other ways to pass. Anything switched on shows as a gold pill above, and a
 * click on the pill turns it off. Rare stack windows this table doesn't draw
 * itself (a paused Resolve All run, ending a continuous effect, a companion,
 * a Wish to use) use Phase's own action panel.
 */
export function ActionCorner({ opponentName, combat }: ActionCornerProps) {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const stackLength = useGameStore((s) => s.gameState?.stack.length ?? 0);
  // Which priority window this is: a new spell on the stack, the next step or
  // the next turn makes Resolve or Pass a different decision.
  const priorityWindow = useGameStore((s) => priorityWindowKey(s.gameState));
  const stackRunPause = useGameStore((s) => s.gameState?.derived?.stack_run_pause);
  const passDestination = useGameStore((s) => s.gameState?.derived?.pass_destination);
  const myTurn = useGameStore((s) => s.gameState?.active_player) === usePlayerId();
  const endOffers = useGameStore((s) => s.endContinuousEffectOffers.length);
  const companion = useGameStore((s) => s.legalActions.some((a) => a.type === "CompanionToHand"));
  const outsideGamePlay = useGameStore((s) => s.legalActions.some((a) => a.type === "PlayFromOutsideGame"));
  const passWithheld = useGameStore(isPassWithheld);
  const autoPassRefused = useGameStore((s) => s.gameState?.derived?.auto_pass_refusal != null);
  const cancelSeats = useGameStore((s) => s.viewerInteraction?.passTurnCancelSeats?.length ?? null);
  const actionPending = useMultiplayerStore((s) => s.actionPending);
  const fullControl = usePreferencesStore(holdsFullControl);
  const holdArmed = usePriorityHold((s) => s.armed || s.active != null);
  const holding = usePriorityHold((s) => s.active != null);
  const cancelHold = usePriorityHold((s) => s.cancel);
  const canAct = useCanActForWaitingState();
  const display = useStateDisplay();
  const openPanel = useTableStore((s) => s.openPanel);
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const liftedId = useTableStore((s) => s.liftedId);
  const lift = useTableStore((s) => s.lift);

  const unusualPriority = canAct && waitingFor?.type === "Priority" && (stackRunPause != null || endOffers > 0 || companion);
  if (unusualPriority) {
    return (
      <div style={{ position: "absolute", bottom: 28, right: 28, zIndex: 20 }}>
        <ActionButton />
      </div>
    );
  }

  const myPriority = canAct && waitingFor?.type === "Priority";
  const endingTurn = display.autoPass === "turnBoundary" || display.autoPass === "myNextTurn";
  const resolving = display.autoPass === "stackResolving";
  const canCancel = cancelSeats === null ? endingTurn || resolving : cancelSeats > 0 || resolving;

  const pills: { text: string; off: () => void }[] = [];
  if (fullControl) pills.push({ text: "Full control this turn", off: () => setFullControl(false) });
  else if (holdArmed) pills.push({ text: holding ? "Holding priority" : "Stop at my next priority", off: cancelHold });
  if ((endingTurn || resolving) && canCancel) {
    pills.push({
      text: resolving ? "Resolving the stack" : "Passing to end of turn",
      off: () => void dispatchAction({ type: "CancelAutoPass" }),
    });
  }

  let button: { text: string; kind: string; go: boolean; onClick?: () => void; settling?: boolean } | null = null;
  // A picked-up hand card: the button plays it, Put back lowers it.
  const liftedLabel = myPriority && !combat && liftedId != null ? playLabel(liftedId) : null;
  if (liftedLabel && liftedId != null) {
    button = { text: liftedLabel, kind: `play:${liftedId}`, go: true, onClick: () => { if (!actionPending) playLiftedCard(liftedId); } };
  } else if (combat) {
    button = {
      text: combat.button.text,
      kind: `combat:${combat.kind}`,
      go: true,
      settling: combat.button.settling,
      onClick: () => { if (!actionPending) combat.button.onClick(); },
    };
  } else if (myPriority) {
    const text = stackLength > 0 ? "Resolve" : passLabel(passDestination, myTurn);
    button = {
      text,
      kind: `pass:${text}:${priorityWindow}`,
      go: true,
      onClick: () => {
        if (!passWithheld && !actionPending) void dispatchAction({ type: "PassPriority" });
      },
    };
  } else if (waitingFor && !canAct && display.act === "them") {
    button = { text: `Waiting for ${opponentName}`, kind: "wait", go: false };
  }

  const menu = [
    ...(combat?.menu.map((m) => ({ ...m, key: "" })) ?? []),
    // Holding priority once: answer your own spell or trigger (Ephemerate on
    // an evoke sacrifice) without stopping at every window this turn.
    ...(fullControl
      ? []
      : [{
          text: holdArmed ? "Don't stop at my next priority" : "Stop at my next priority",
          key: "H",
          onClick: togglePriorityHold,
        }]),
    {
      text: fullControl ? "Turn off full control" : "Full control this turn",
      key: "F",
      onClick: () => setFullControl(!fullControl),
    },
    ...(myPriority && !endingTurn && !autoPassRefused
      ? [{ text: "Pass to end of turn", key: "Enter", onClick: () => void dispatchPassTurn() }]
      : []),
    { text: "Stops", key: "", onClick: () => setOpenPanel("stops") },
  ];

  return (
    <>
      <div style={{ position: "absolute", bottom: 28, right: 28, display: "flex", flexDirection: "column", alignItems: "flex-end", gap: 10, zIndex: 20 }}>
        {/* Wish: the unused permission lasts the turn, so it sits beside the
            usual controls instead of replacing them. */}
        {myPriority && !combat && outsideGamePlay && (
          <button
            type="button"
            className="tt-pill"
            style={{ height: 40 }}
            disabled={actionPending}
            onClick={() => {
              if (actionPending) return;
              lift(null);
              void dispatchAction({ type: "PlayFromOutsideGame" });
            }}
          >
            Play from Sideboard
          </button>
        )}
        {liftedLabel && (
          <button type="button" className="tt-pill" style={{ height: 40 }} onClick={() => lift(null)}>
            Put back
          </button>
        )}
        {pills.map((p) => (
          <button key={p.text} type="button" className="tt-auto" onClick={p.off} aria-label={`${p.text}: turn off`}>
            {p.text}
            <span style={{ marginLeft: 8, opacity: 0.7 }}>×</span>
          </button>
        ))}
        <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
          {button && (
            <MainButton
              text={button.text}
              kind={button.kind}
              go={button.go}
              onClick={button.onClick}
              disabled={!button.go || actionPending}
              settling={button.settling}
            />
          )}
          <button
            type="button"
            className="tt-caret"
            aria-label="More ways to pass"
            aria-expanded={openPanel === "menu"}
            onClick={() => setOpenPanel(openPanel === "menu" ? null : "menu")}
          >
            ▾
          </button>
        </div>
      </div>
      {openPanel === "menu" && (
        <div className="tt-menu" style={{ right: 28, bottom: 92 }} role="menu">
          {menu.map((m) => (
            <button
              key={m.text}
              type="button"
              role="menuitem"
              className="tt-mi"
              onClick={() => {
                setOpenPanel(null);
                m.onClick();
              }}
            >
              <span>{m.text}</span>
              <span className="tt-mk">{m.key}</span>
            </button>
          ))}
        </div>
      )}
    </>
  );
}
