import { useEffect, useRef, type KeyboardEvent } from "react";

import type { Phase, PhaseStop, PhaseStopScope } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { useTableStore } from "./tableStore.ts";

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

interface StepStripProps {
  myTurn: boolean;
  turnLabel: string;
  top: number;
  left: number;
  right: number;
}

/** Turn label, the steps with the current one lit and your stops as dots, and Stops. */
export function StepStrip({ myTurn, turnLabel, top, left, right }: StepStripProps) {
  const phase = useGameStore((s) => s.gameState?.phase);
  // CR 702.40a: the engine's table-wide storm count, in plain words, once it can matter.
  const storm = useGameStore((s) => s.gameState?.derived?.storm_count ?? 0);
  const stops = usePreferencesStore((s) => s.phaseStops);
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const openPanel = useTableStore((s) => s.openPanel);
  const cur = stripIndex(phase);
  return (
    <div style={{ position: "absolute", top, left, right, display: "flex", justifyContent: "center", alignItems: "center", gap: 14 }}>
      <span style={{ fontSize: 12, color: "var(--tt-muted)", whiteSpace: "nowrap" }}>
        {turnLabel}
        {storm > 1 ? ` · ${storm} spells cast this turn` : ""}
      </span>
      <div className="tt-strip">
        {STRIP.map((s, i) => (
          <span key={s.phase} className={`tt-stp${i === cur ? " cur" : ""}`}>
            {s.label}
            {stopsOn(stops, s.phase, myTurn) && <i className="tt-dot" />}
          </span>
        ))}
      </div>
      <button
        type="button"
        className="tt-pill"
        style={{ height: 32, fontSize: 12 }}
        onClick={() => setOpenPanel(openPanel === "stops" ? null : "stops")}
      >
        Stops
      </button>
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
      <span style={{ width: 96, fontSize: 12, color: "var(--tt-muted)" }}>{mine ? "Your turn" : `${opponentName}'s turn`}</span>
      {STRIP.map((s, col) => {
        // With fixed stops the engine always stops you in your own main phases.
        const forced = fixedStops && mine && (s.phase === "PreCombatMain" || s.phase === "PostCombatMain");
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
