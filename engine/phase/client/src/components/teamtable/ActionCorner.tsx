import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { dispatchAction } from "../../game/dispatch.ts";
import { usePassRun, type PassRunKind } from "../../game/passRun.ts";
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
import { cancelPayment, OwedMana, pay, usePayPrompt } from "./PayBar.tsx";
import { beginPassPress, cancelPassPress, endPassPress, HOLD_MS, mayArmNow, passWindowKey, usePassPress } from "./passPress.ts";
import { priorityWindowKey, useTableStore } from "./tableStore.ts";
import { TakebackButton } from "./TakebackButton.tsx";
import { WaitingLabel } from "./WaitingLabel.tsx";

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

/**
 * Starts a held pass from the menu or Pass all, on the state on screen.
 * `pressedOn` is the window (passWindowKey) a pointer press began on: a press
 * held across a new window (Ana's end step into my turn) starts nothing, so
 * a click never passes a window the player had not seen when pressing.
 */
function startRun(kind: PassRunKind, pressedOn: string | null = null): void {
  const store = useGameStore.getState();
  if (pressedOn != null && pressedOn !== passWindowKey(store)) return;
  if (store.gameState) usePassRun.getState().start(kind, store.gameState);
}

/** The window a pointer press began on, for the click that ends it (null: a key press). */
function usePressedWindow(): { down: () => void; take: (e: React.MouseEvent) => string | null } {
  const at = useRef<string | null>(null);
  return {
    down: () => { at.current = passWindowKey(useGameStore.getState()); },
    take: (e) => {
      const key = e.detail === 0 ? null : at.current;
      at.current = null;
      return key;
    },
  };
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
 * and a quick second click must not pass on that one too. The prompt is read
 * by content and priority window (passWindowKey): the same decision published
 * again does not restart the wait.
 */
/**
 * What Enter presses: the main button while it shows a decision (attackers,
 * blockers). `before` runs only when the press is taken (not settling, not
 * disabled), just before it is sent. Returns whether it was taken.
 */
let confirmMain: ((before?: () => void) => boolean) | null = null;
export function pressMainConfirm(before?: () => void): boolean {
  return confirmMain?.(before) ?? false;
}

/**
 * mtg-hillengine fork: a pass button (`pass`) can also be pressed and held,
 * like Space: it fills over HOLD_MS, and a full hold starts a held pass
 * instead of the click. A pointer press that began on a pass button clicks
 * only if it ended as a tap on the window it began on: a press that became a
 * held pass, or outlived its window (the button may now say "No attacks"),
 * sends nothing. A decision button (`confirm`) is what Enter presses. The
 * second click of a double-click never acts: after a cast or a pass the
 * button already means something else.
 */
function MainButton({ text, trail, kind, go, onClick, disabled, pass = false, confirm = false, settling = false, settleOnPrompt = true, title }: {
  text: ReactNode;
  /** Drawn after the text, left out of the button's name (the mana still owed beside Pay). */
  trail?: ReactNode;
  /** What the button does now: a new kind (or a new prompt) restarts the settle. */
  kind: string;
  go: boolean;
  /** Returns false when it did nothing. */
  onClick?: () => void | boolean;
  disabled: boolean;
  pass?: boolean;
  confirm?: boolean;
  /** The button is waiting out a guard (drawn dimmed). */
  settling?: boolean;
  title?: string;
  /**
   * Whether a new prompt under the same kind restarts the settle. Off for Pay:
   * each land tapped while paying is a new prompt, and Pay still means Pay.
   */
  settleOnPrompt?: boolean;
}) {
  // The prompt by content and window, not by object: a state update that
  // repeats the same prompt is not a new decision and must not restart the
  // wait (the prompt guard in promptClick.ts compares content the same way).
  const prompt = useGameStore(passWindowKey);
  const filling = usePassPress((s) => s.since != null) && pass;
  const running = usePassRun((s) => s.run != null);
  const changedAt = useRef(0);
  // Drawn dimmed while a click would still be dropped, so a button never looks
  // ready before it takes a click.
  const [arriving, setArriving] = useState(false);
  // How the last pointer press ended, if it began on a pass button: the click that follows obeys it.
  const pressEnded = useRef<"tap" | "dropped" | null>(null);
  const pressedAsPass = useRef(false);
  const settleKey = settleOnPrompt ? prompt : null;
  // Before paint: the first frame of a new meaning is already dimmed, and a
  // click in that frame is already measured from the change.
  useLayoutEffect(() => {
    changedAt.current = performance.now();
    setArriving(true);
    const timer = window.setTimeout(() => setArriving(false), BUTTON_SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [kind, settleKey]);
  const settled = () => performance.now() - changedAt.current >= BUTTON_SETTLE_MS;
  const send = useRef<(before?: () => void) => boolean>(() => false);
  // `before` (Shift+Enter's stop) runs only when the press acted: a play the
  // card can't make sends nothing and arms nothing.
  send.current = (before) => {
    if (disabled || !settled() || !onClick) return false;
    if (onClick() === false) return false;
    before?.();
    return true;
  };
  useEffect(() => {
    if (!confirm) return;
    const fire = (before?: () => void) => send.current(before);
    confirmMain = fire;
    return () => {
      if (confirmMain === fire) confirmMain = null;
    };
  }, [confirm]);
  return (
    <button
      type="button"
      className={`tt-btn ${go ? "tt-go" : "tt-idle"}${filling ? " tt-filling" : ""}${settling ? " tt-settling" : ""}${arriving && go && !running ? " tt-arriving" : ""}`}
      data-main-button=""
      data-confirm={confirm ? "" : undefined}
      title={title}
      style={filling ? ({ "--tt-hold-ms": `${HOLD_MS}ms` } as React.CSSProperties) : undefined}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        pressedAsPass.current = pass;
        pressEnded.current = null;
        if (pass && settled()) beginPassPress(e.shiftKey, "pointer");
      }}
      onPointerUp={() => {
        if (pressedAsPass.current) pressEnded.current = endPassPress("pointer");
      }}
      onPointerLeave={() => cancelPassPress("pointer")}
      onPointerCancel={() => cancelPassPress("pointer")}
      // A long press on touch opens no context menu.
      onContextMenu={pass ? (e) => e.preventDefault() : undefined}
      onClick={(e) => {
        if (e.detail > 1) return;
        const ended = pressEnded.current;
        const fromPassPress = pressedAsPass.current && e.detail > 0;
        pressEnded.current = null;
        pressedAsPass.current = false;
        if (fromPassPress && ended !== "tap") return;
        send.current();
      }}
      disabled={disabled || settling}
    >
      {filling && <span className="tt-fill" aria-hidden />}
      <span style={{ position: "relative" }}>{text}{trail}</span>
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
  const cancelSeats = useGameStore((s) => s.viewerInteraction?.passTurnCancelSeats?.length ?? null);
  const actionPending = useMultiplayerStore((s) => s.actionPending);
  const fullControl = usePreferencesStore(holdsFullControl);
  const holdArmed = usePriorityHold((s) => s.armed || s.active != null);
  const holding = usePriorityHold((s) => s.active != null);
  const run = usePassRun((s) => s.run?.kind ?? null);
  const cancelRun = usePassRun((s) => s.cancel);
  const cancelHold = usePriorityHold((s) => s.cancel);
  const canAct = useCanActForWaitingState();
  const display = useStateDisplay();
  const openPanel = useTableStore((s) => s.openPanel);
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const menuAt = useTableStore((s) => s.menuAt);
  const liftedId = useTableStore((s) => s.liftedId);
  const lift = useTableStore((s) => s.lift);
  const paying = usePayPrompt();

  const unusualPriority = canAct && waitingFor?.type === "Priority" && (stackRunPause != null || endOffers > 0 || companion);
  // Phase's own panel stands in for this corner then, and has no passing
  // menu: a right-click on the table must not leave an unseen one open.
  useEffect(() => {
    if (unusualPriority && openPanel === "menu") setOpenPanel(null);
  }, [unusualPriority, openPanel, setOpenPanel]);
  // A menu opened at the pointer stays on the table, measured once drawn.
  const menuRef = useRef<HTMLDivElement>(null);
  const passAllPress = usePressedWindow();
  const menuPress = usePressedWindow();
  useLayoutEffect(() => {
    const menu = menuRef.current;
    const stage = menu?.offsetParent as HTMLElement | null;
    if (!menu || !stage || !menuAt) return;
    menu.style.left = `${Math.max(8, Math.min(menuAt.left, stage.clientWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(menuAt.top, stage.clientHeight - menu.offsetHeight - 8))}px`;
  }, [menuAt, openPanel]);
  if (unusualPriority) {
    return (
      <div style={{ position: "absolute", bottom: 28, right: 28, display: "flex", flexDirection: "column", alignItems: "flex-end", gap: 10, zIndex: 20 }}>
        <TakebackButton opponentName={opponentName} />
        <ActionButton />
      </div>
    );
  }

  const myPriority = canAct && waitingFor?.type === "Priority";
  // Waiting on the opponent: a held pass can be set up now for the windows to come.
  const mayArm = !myPriority && mayArmNow();
  // The held pass, for a mouse and in plain sight (Dave, 2026-12-17): with
  // nothing on the stack, on your priority or while waiting on them.
  const passAll = !combat && liftedId == null && stackLength === 0 && run == null && ((myPriority && !passWithheld) || mayArm);
  const endingTurn = display.autoPass === "turnBoundary" || display.autoPass === "myNextTurn";
  const resolving = display.autoPass === "stackResolving";
  const canCancel = cancelSeats === null ? endingTurn || resolving : cancelSeats > 0 || resolving;

  const pills: { text: string; key?: string; off: () => void }[] = [];
  if (fullControl) pills.push({ text: "Full control this turn", off: () => setFullControl(false) });
  else if (holdArmed) pills.push({ text: holding ? "Holding priority" : "Stop at my next priority", off: cancelHold });
  if (run) {
    pills.push({
      text: run === "stack" ? "Resolving the stack" : run === "turn" ? `Passing until ${opponentName} acts` : `Passing to end of turn, even if ${opponentName} acts`,
      key: "Esc",
      off: cancelRun,
    });
  }
  if ((endingTurn || resolving) && canCancel) {
    pills.push({
      text: resolving ? "Resolving the stack" : "Passing to end of turn",
      off: () => void dispatchAction({ type: "CancelAutoPass" }),
    });
  }

  let button: { text: ReactNode; trail?: ReactNode; kind: string; go: boolean; onClick?: () => void | boolean; pass?: boolean; confirm?: boolean; settling?: boolean; settleOnPrompt?: boolean; title?: string } | null = null;
  // A picked-up hand card: the button plays it, Put back lowers it.
  const liftedLabel = myPriority && !combat && liftedId != null ? playLabel(liftedId) : null;
  if (liftedLabel && liftedId != null) {
    button = { text: liftedLabel, kind: `play:${liftedId}`, go: true, confirm: true, onClick: () => !actionPending && playLiftedCard(liftedId) };
  } else if (combat) {
    button = {
      text: combat.button.text,
      kind: `combat:${combat.kind}`,
      go: true,
      confirm: true,
      settling: combat.button.settling,
      onClick: () => { if (!actionPending) combat.button.onClick(); },
    };
  } else if (paying) {
    // Paying by hand: the lands stay clear, Pay taps whatever is still owed.
    button = { text: "Pay", trail: <OwedMana />, kind: "pay", go: true, confirm: true, settleOnPrompt: false, onClick: () => !actionPending && pay() };
  } else if (myPriority) {
    const text = stackLength > 0 ? "Resolve" : passLabel(passDestination, myTurn);
    button = {
      text,
      kind: `pass:${text}:${priorityWindow}`,
      go: true,
      pass: true,
      onClick: () => {
        if (!passWithheld && !actionPending) void dispatchAction({ type: "PassPriority" });
      },
    };
  } else if (waitingFor && !canAct && display.act === "them") {
    // Not a pass: a click does nothing, but a held press (or Space) sets up a held pass.
    button = {
      text: <WaitingLabel name={opponentName} />,
      kind: "wait",
      go: false,
      pass: mayArm,
      title: !mayArm ? undefined
        : stackLength > 0 ? "Hold to keep passing until the stack is empty"
        : `Hold to keep passing until ${opponentName} acts or your turn`,
    };
  }

  const side = combat?.side ?? (paying ? { text: "Cancel", onClick: cancelPayment } : null);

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
    // The held passes, for a mouse: the same runs as holding Space.
    ...((myPriority && !passWithheld) || mayArm
      ? [
          {
            text: stackLength > 0 ? "Resolve the stack" : `Pass all: until ${opponentName} acts or your turn`,
            key: "Hold Space",
            onClick: (pressedOn: string | null) => startRun(stackLength > 0 ? "stack" : "turn", pressedOn),
          },
          {
            text: `Pass to end of turn, even if ${opponentName} acts`,
            key: "⇧ Hold Space",
            onClick: (pressedOn: string | null) => startRun("always", pressedOn),
          },
        ]
      : []),
    { text: "Stops", key: "S", onClick: () => setOpenPanel("stops") },
    { text: "All keys", key: "?", onClick: () => setOpenPanel("keys") },
  ];

  return (
    <>
      <div style={{ position: "absolute", bottom: 28, right: 28, display: "flex", flexDirection: "column", alignItems: "flex-end", gap: 10, zIndex: 20 }}>
        {/* On top: when one goes, nothing below it moves under the pointer.
            Pass all sits right, so Take back going moves nothing either. */}
        <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
          <TakebackButton opponentName={opponentName} />
          {passAll && (
            <button
              type="button"
              className="tt-pill tt-pass-all"
              data-pass-all=""
              title={`Keep passing until ${opponentName} acts or your next turn (hold Space). Shift-click: pass the whole turn, even if ${opponentName} acts.`}
              onPointerDown={passAllPress.down}
              onClick={(e) => {
                const pressedOn = passAllPress.take(e);
                // The pill goes when the run starts: a second click must not land on what slides in.
                if (e.detail > 1) return;
                e.currentTarget.blur();
                startRun(e.shiftKey ? "always" : "turn", pressedOn);
              }}
            >
              Pass all
            </button>
          )}
        </div>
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
        {pills.map((p, i) => (
          <button
            key={`${i}:${p.text}`}
            type="button"
            className="tt-auto"
            // A double-click on whatever started it (Pass all) must not stop it here.
            onClick={(e) => { if (e.detail <= 1) p.off(); }}
            aria-label={`${p.text}: turn off`}
          >
            {p.text}
            <span style={{ marginLeft: 8, opacity: 0.7 }}>{p.key ?? "×"}</span>
          </button>
        ))}
        <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
          {side && (
            <button
              type="button"
              className={`tt-pill${paying ? " tt-pay" : ""}`}
              style={{ height: 40 }}
              disabled={actionPending}
              onClick={(event) => {
                // The second click of a double-click lands on whatever moved under it.
                if (event.detail > 1 || actionPending) return;
                side.onClick();
              }}
            >
              {side.text}
            </button>
          )}
          {button && (
            <MainButton
              text={button.text}
              trail={button.trail}
              kind={button.kind}
              go={button.go}
              onClick={button.onClick}
              pass={button.pass}
              confirm={button.confirm}
              disabled={(!button.go && !button.pass) || actionPending}
              settling={button.settling}
              title={button.title}
              settleOnPrompt={button.settleOnPrompt}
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
        <div ref={menuRef} className="tt-menu" style={menuAt ?? { right: 28, bottom: 92 }} role="menu">
          {menu.map((m) => (
            <button
              key={m.text}
              type="button"
              role="menuitem"
              className="tt-mi"
              onPointerDown={menuPress.down}
              onClick={(e) => {
                const pressedOn = menuPress.take(e);
                setOpenPanel(null);
                m.onClick(pressedOn);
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
