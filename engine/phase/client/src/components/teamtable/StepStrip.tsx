import { useEffect, useRef, useState, type KeyboardEvent } from "react";

import type { Phase, PhaseStop, PhaseStopScope } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useMotionLevel } from "./motion/prefs.ts";
import type { MotionLevel } from "./motion/timing.ts";
import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { useTableStore } from "./tableStore.ts";
import { oneTurnPhases, toggleTurnStop, useTurnStops } from "../../stores/turnStops.ts";
import { useShallow } from "zustand/react/shallow";

/** The steps a player can stop at, in turn order, with the strip's short names. */
export const STRIP: ReadonlyArray<{ phase: Phase; label: string }> = [
  { phase: "Upkeep", label: "Upkeep" },
  { phase: "Draw", label: "Draw" },
  { phase: "PreCombatMain", label: "Main" },
  { phase: "BeginCombat", label: "Combat" },
  { phase: "DeclareAttackers", label: "Attackers" },
  { phase: "DeclareBlockers", label: "Blockers" },
  { phase: "CombatDamage", label: "Damage" },
  { phase: "EndCombat", label: "End combat" },
  { phase: "PostCombatMain", label: "Main 2" },
  { phase: "End", label: "End" },
  { phase: "Cleanup", label: "Cleanup" },
];

/** Where the current step sits on the strip (untap has no slot). */
function stripIndex(phase: Phase | undefined): number {
  return STRIP.findIndex((s) => s.phase === phase);
}

function stopsOn(stops: readonly PhaseStop[], phase: Phase, mine: boolean): boolean {
  return stops.some(
    (s) => s.phase === phase && (s.scope === "AllTurns" || s.scope === (mine ? "OwnTurn" : "OpponentsTurns")),
  );
}

/** Rebuilds the stop list after toggling one step on one side's turns. */
function toggledStops(stops: readonly PhaseStop[], phase: Phase, mine: boolean): PhaseStop[] {
  const own = stopsOn(stops, phase, true);
  const theirs = stopsOn(stops, phase, false);
  const nextOwn = mine ? !own : own;
  const nextTheirs = mine ? theirs : !theirs;
  const rest = stops.filter((s) => s.phase !== phase);
  const scope: PhaseStopScope | null = nextOwn && nextTheirs ? "AllTurns" : nextOwn ? "OwnTurn" : nextTheirs ? "OpponentsTurns" : null;
  return scope ? [...rest, { phase, scope }] : rest;
}

/** With fixed stops the engine always stops you in your own main phases. */
function forcedStop(fixedStops: boolean, phase: Phase, mine: boolean): boolean {
  return fixedStops && mine && (phase === "PreCombatMain" || phase === "PostCombatMain");
}

/** How long the lit step rests on each step it walks through. */
export const STEP_WALK_MS = 110;

/**
 * The lit step, walking through the steps the game passed on its way, one at
 * a time, so a jump from Main to Attackers reads as a move and not a cut. A
 * new turn walks up from its first step. Only with full motion.
 */
export function useWalkingIndex(target: number, turn: number, level: MotionLevel): number {
  const [shown, setShown] = useState(target);
  const last = useRef({ target, turn });
  useEffect(() => {
    const prev = last.current;
    last.current = { target, turn };
    const from = prev.turn === turn ? prev.target : -1;
    if (level !== "full" || target < 0 || target <= from + 1) {
      setShown(target);
      return;
    }
    let i = Math.max(from, -1) + 1;
    setShown(i);
    const timer = window.setInterval(() => {
      i += 1;
      setShown(i);
      if (i >= target) window.clearInterval(timer);
    }, STEP_WALK_MS);
    return () => window.clearInterval(timer);
  }, [target, turn, level]);
  return shown;
}

interface StepStripProps {
  /** Whose turn it is: the lit step is gold on yours, blue on theirs. */
  myTurn: boolean;
  opponentName: string;
  top: number;
  left: number;
  right: number;
}

/** Room along the top for the steps: clear of the far player's name and hand, and of the buttons on the right. */
export function stepsRoom(stageWidth: number): { left: number; right: number } {
  return stageWidth < 1400 ? { left: 290, right: 130 } : { left: 200, right: 200 };
}
export const STEPS_TOP = 8;

/**
 * The steps with the current one lit, in the colour of whose turn it is. Your
 * saved stops show as small dots over a step, for both turns at once: gold for
 * your turn, blue for the opponent's. A click on a step still to
 * come this turn stops you there this turn only (MTGO's one-turn stop; Dave,
 * 2026-12-17), ringed until the turn ends; a second click removes it. The
 * Stops pill beside it edits the saved stops.
 */
export function StepStrip({ myTurn, opponentName, top, left, right }: StepStripProps) {
  const phase = useGameStore((s) => s.gameState?.phase);
  const turn = useGameStore((s) => s.gameState?.turn_number ?? 0);
  const game = useGameStore((s) => s.gameState?.game_number ?? 1);
  const fixedStops = useGameStore((s) => s.gameState?.format_config?.fixed_stops === true);
  const stops = usePreferencesStore((s) => s.phaseStops);
  const once = useTurnStops(useShallow((s) => oneTurnPhases({ turn_number: turn, game_number: game }, s)));
  const session = useGameStore((s) => s.gameSessionGeneration);
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const openPanel = useTableStore((s) => s.openPanel);
  const level = useMotionLevel();
  const now = stripIndex(phase);
  const cur = useWalkingIndex(now, turn, level);
  return (
    <div className="tt-steps" style={{ top, left, right }}>
      <div className="tt-strip" data-turn={myTurn ? "mine" : "theirs"} role="group" aria-label="Steps">
        {STRIP.map((s, i) => {
          const mine = forcedStop(fixedStops, s.phase, true) || stopsOn(stops, s.phase, true);
          const theirs = stopsOn(stops, s.phase, false);
          const marked = once.includes(s.phase);
          // Steps still to come this turn; Cleanup has no priority to stop in.
          const markable = i > now && s.phase !== "Cleanup";
          const saved = mine && theirs
            ? "You stop here on both turns"
            : mine ? "You stop here on your turn" : theirs ? `You stop here on ${opponentName}'s turn` : null;
          const title = [
            marked ? `You stop here this turn. Click: don't stop here this turn` : markable ? "Click: stop here this turn" : null,
            saved,
          ].filter(Boolean).join(". ") || undefined;
          return (
            <button
              key={s.phase}
              type="button"
              className={`tt-stp${i === cur ? " cur" : ""}${marked ? " once" : ""}`}
              data-step={s.phase}
              aria-pressed={markable || marked ? marked : undefined}
              disabled={!markable && !marked}
              title={title}
              onClick={(e) => {
                // Focus left on a step would let Space click it again.
                e.currentTarget.blur();
                toggleTurnStop(s.phase, session, game, turn);
              }}
            >
              {s.label}
              {mine && <i className="tt-arw up" />}
              {theirs && <i className="tt-arw dn" />}
            </button>
          );
        })}
      </div>
      <button
        type="button"
        className="tt-pill"
        onClick={() => setOpenPanel(openPanel === "stops" ? null : "stops")}
      >
        Stops
      </button>
    </div>
  );
}

/**
 * Whose turn it is, at the left edge beside the step strip: "Your turn 7" with
 * a gold dot, "Ana's turn 7" with a blue one, and the spells cast this turn
 * under it once that can matter.
 */
export function TurnLine({ label, myTurn, top }: { label: string; myTurn: boolean; top: number }) {
  // CR 702.40a: the engine's table-wide storm count, in plain words, once it can matter.
  const storm = useGameStore((s) => s.gameState?.derived?.storm_count ?? 0);
  if (!label) return null;
  return (
    <div className="tt-turnline" style={{ top }}>
      <span className="tt-turn" data-turn={myTurn ? "mine" : "theirs"}>{label}</span>
      {storm > 1 && <span className="tt-storm">{storm} spells cast this turn</span>}
    </div>
  );
}

/**
 * Arrow keys move between the toggles: left and right along a row, up and down
 * between your turn and theirs. Space or Enter switches the focused step (the
 * button's own activation).
 */
function moveFocus(e: KeyboardEvent<HTMLDivElement>): void {
  const step = { ArrowLeft: [0, -1], ArrowRight: [0, 1], ArrowUp: [-1, 0], ArrowDown: [1, 0] }[e.key];
  const from = (e.target as Element).closest<HTMLElement>("[data-stop-row]");
  if (!step || !from || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  const row = Number(from.dataset.stopRow) + step[0];
  const col = Math.min(Math.max(Number(from.dataset.stopCol) + step[1], 0), STRIP.length - 1);
  e.currentTarget.querySelector<HTMLElement>(`[data-stop-row="${Math.min(Math.max(row, 0), 1)}"][data-stop-col="${col}"]`)?.focus();
}

/** Two rows of step toggles (your turn, their turn) and the auto-pass switch. */
export function StopsEditor({ opponentName, top, myTurn }: { opponentName: string; top: number; myTurn: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  // Opened (from S or the Stops button), focus sits on the step the game is in, on the row of whose turn it is.
  useEffect(() => {
    const at = Math.max(stripIndex(useGameStore.getState().gameState?.phase), 0);
    ref.current?.querySelector<HTMLElement>(`[data-stop-row="${myTurn ? 0 : 1}"][data-stop-col="${at}"]`)?.focus();
    // Only when it opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const stops = usePreferencesStore((s) => s.phaseStops);
  const setPhaseStops = usePreferencesStore((s) => s.setPhaseStops);
  const fixedStops = useGameStore((s) => s.gameState?.format_config?.fixed_stops === true);
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const row = (mine: boolean) => (
    <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
      <span style={{ width: 110, fontSize: 12, color: "var(--tt-muted)", display: "flex", alignItems: "center", gap: 6 }}>
        <i className={`tt-arw-key ${mine ? "up" : "dn"}`} aria-hidden />
        {mine ? "Your turn" : `${opponentName}'s turn`}
      </span>
      {STRIP.map((s, col) => {
        const forced = forcedStop(fixedStops, s.phase, mine);
        const on = forced || stopsOn(stops, s.phase, mine);
        return (
          <button
            key={s.phase}
            type="button"
            className={`tt-tg${on ? " on" : ""}`}
            data-stop-row={mine ? 0 : 1}
            data-stop-col={col}
            aria-pressed={on}
            aria-disabled={forced || undefined}
            onClick={forced ? undefined : () => setPhaseStops(toggledStops(stops, s.phase, mine))}
            style={forced ? { cursor: "default", opacity: 0.8 } : undefined}
          >
            {s.label}
          </button>
        );
      })}
    </div>
  );
  return (
    <div
      ref={ref}
      className="tt-sheet"
      role="dialog"
      aria-label="Stops"
      onKeyDown={moveFocus}
      style={{ top, left: "50%", transform: "translateX(-50%)", padding: "14px 16px", display: "flex", flexDirection: "column", gap: 8 }}
    >
      {row(true)}
      {row(false)}
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", paddingTop: 6, gap: 16 }}>
        <span style={{ fontSize: 12, color: "var(--tt-muted)" }}>
          {fixedStops
            ? `You always stop when ${opponentName} casts, activates or triggers something. Your own spells and triggers pass on; press H to stop at your next priority.`
            : ""}
        </span>
        <button
          type="button"
          onClick={() => setOpenPanel(null)}
          style={{ height: 32, padding: "0 14px", borderRadius: 99, border: 0, background: "var(--tt-text)", color: "#17181c", fontSize: 13, fontWeight: 600 }}
        >
          Done
        </button>
      </div>
    </div>
  );
}

/** How long a new turn's name stays in the middle of the table. */
export const TURN_BANNER_MS = 1100;

/** "Ana's turn 6" in the middle of the table for a moment when the turn changes. */
export function TurnBanner({ turn, label, top }: { turn: number; label: string; top: number }) {
  const [shown, setShown] = useState<string | null>(null);
  const seen = useRef(turn);
  const level = useMotionLevel();
  useEffect(() => {
    if (seen.current === turn) return;
    seen.current = turn;
    if (!label) return;
    setShown(label);
    const timer = window.setTimeout(() => setShown(null), TURN_BANNER_MS);
    return () => window.clearTimeout(timer);
    // The label follows the turn; a name arriving late is no new turn.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [turn]);
  if (!shown) return null;
  return (
    <div className="tt-banner" style={{ top, animation: level === "off" ? "none" : undefined }} aria-live="polite">
      {shown}
    </div>
  );
}
