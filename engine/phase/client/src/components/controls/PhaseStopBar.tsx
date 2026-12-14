import type { ParseKeys, TFunction } from "i18next";
import type { Phase, PhaseStopScope } from "../../adapter/types";
import { Fragment, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useIsCompactHeight } from "../../hooks/useIsCompactHeight.ts";
import { useStateDisplay } from "../../hooks/useStateDisplay.ts";
import { useGameStore } from "../../stores/gameStore";
import { usePreferencesStore } from "../../stores/preferencesStore";
import { GameplayTooltip } from "../ui/GameplayTooltip.tsx";
import { PhaseIconFor } from "./phaseIcons.tsx";

// Turn-phase glyphs live in `./phaseIcons.tsx` — one hand-written SVG component
// per phase, in the same shape as `chrome/SparkleIcon.tsx` and
// `chrome/navIcons.tsx`. Two phases used to render visually identical inline
// SVGs here (both main phases were the same diamond; begin-combat and
// combat-damage were both crossed swords), which left the bar with no visual
// cue for which phase a click would set a stop on. `phaseIcons.tsx` documents
// the mapping and the shape language.
//
// Sizing note: each glyph is drawn on a 24-unit grid and defaults to 16px. The
// classes at the call sites carry the responsive sizes and are what actually
// decide the rendered box (`PhaseDot` below, plus the mobile chip/sheet's own
// `[&>svg]:h-*` containers). They are one step above the 10/14px the old 14-grid
// glyphs used, because a 2-unit stroke on a 24 grid is optically thinner at the
// same pixel size: at 10px it scales to ~0.83px and reads as a hairline.

const LEFT_PHASES: Phase[] = ["Upkeep", "Draw", "PreCombatMain"];
const RIGHT_PHASES: Phase[] = ["PostCombatMain", "End", "Cleanup"];
const COMBAT_PHASES: Phase[] = [
  "BeginCombat",
  "DeclareAttackers",
  "DeclareBlockers",
  "CombatDamage",
  "EndCombat",
];

/** Every step that can grant priority, in turn order. */
export const PHASE_TILE_ORDER: readonly Phase[] = [...LEFT_PHASES, ...COMBAT_PHASES, ...RIGHT_PHASES];

// i18n key suffix per phase, used to look up the localized label/description
// from the `phaseStop` group in game.json (e.g. `phaseStop.untapLabel`).
export const PHASE_KEY = {
  Untap: "untap",
  Upkeep: "upkeep",
  Draw: "draw",
  PreCombatMain: "preCombatMain",
  BeginCombat: "beginCombat",
  DeclareAttackers: "declareAttackers",
  DeclareBlockers: "declareBlockers",
  CombatDamage: "combatDamage",
  EndCombat: "endCombat",
  PostCombatMain: "postCombatMain",
  End: "end",
  Cleanup: "cleanup",
} as const satisfies Record<Phase, string>;

type PhaseTranslate = TFunction<"game">;

/** Whose turns a stop applies to. A phase's stop is one engine `PhaseStop`
 *  whose scope covers either side or both; the UI edits each side on its own,
 *  as MTGO and Arena keep separate stops for your turn and the opponent's. */
export type StopSide = "mine" | "theirs";

const SIDE_TOOLTIP_KEY = {
  mine: { on: "phaseStop.sideOnMine", off: "phaseStop.sideOffMine" },
  theirs: { on: "phaseStop.sideOnTheirs", off: "phaseStop.sideOffTheirs" },
} as const satisfies Record<StopSide, Record<"on" | "off", ParseKeys<"game">>>;

/** The stop-bar hue for each side: emerald for your turns (the "you act"
 *  tone), rose for opponents' turns, matching the turn plate colours. */
export const SIDE_BAR_CLASS: Record<StopSide, string> = {
  mine: "bg-emerald-400",
  theirs: "bg-rose-400",
};

export const SIDE_BORDER_CLASS: Record<StopSide, string> = {
  mine: "border-emerald-400",
  theirs: "border-rose-400",
};

function scopeCovers(scope: PhaseStopScope, side: StopSide): boolean {
  return scope === "AllTurns" || scope === (side === "mine" ? "OwnTurn" : "OpponentsTurns");
}

function scopeFor(mine: boolean, theirs: boolean): PhaseStopScope | null {
  if (mine && theirs) return "AllTurns";
  if (mine) return "OwnTurn";
  if (theirs) return "OpponentsTurns";
  return null;
}

function phaseTileIndex(phase: Phase | undefined): number {
  if (phase === undefined) return -1;
  return PHASE_TILE_ORDER.indexOf(phase);
}

const PHASE_FLASH_MS = 600;

/**
 * True for `PHASE_FLASH_MS` after this tile became the current step, so the new
 * tile can flash (mock-up `.flash`). The first render at the current phase never
 * flashes, and speed 0 suppresses it; the CSS media query suppresses the
 * animation itself under reduced motion.
 */
function usePhaseFlash(isActive: boolean, speed: number): boolean {
  const currentPhase = useGameStore((s) => s.gameState?.phase);
  const seenPhase = useRef<Phase | undefined>(undefined);
  const [flash, setFlash] = useState(false);

  useLayoutEffect(() => {
    const previous = seenPhase.current;
    seenPhase.current = currentPhase;
    if (!isActive || !(speed > 0) || previous === undefined || previous === currentPhase) {
      setFlash(false);
      return;
    }
    setFlash(true);
    const timer = window.setTimeout(() => setFlash(false), PHASE_FLASH_MS * speed);
    return () => window.clearTimeout(timer);
  }, [currentPhase, isActive, speed]);

  return flash;
}

function getPhaseTooltip(
  t: PhaseTranslate,
  phase: Phase,
  side: StopSide,
  on: boolean,
  isActive: boolean,
): string {
  const key = PHASE_KEY[phase];
  return t("phaseStop.tooltip", {
    label: t(`phaseStop.${key}Label`),
    description: t(`phaseStop.${key}Description`),
    stopText: t(SIDE_TOOLTIP_KEY[side][on ? "on" : "off"]),
    activeText: isActive ? ` ${t("phaseStop.tooltipCurrentPhase")}` : "",
  });
}

/**
 * Single authority for reading and toggling one phase's stop on one side.
 * The engine keeps one scoped stop per phase; this maps the two independent
 * toggles (your turns, opponents' turns) onto that scope. Shared by the
 * desktop tiles and the mobile phase-stop sheet.
 *
 * Updates in place so array order is preserved — `useGameplayPreferencesSync`
 * dedupes by positional comparison, so appending would reorder and force a
 * redundant engine dispatch even when the set of stops is unchanged.
 */
export function usePhaseStopSide(phase: Phase, side: StopSide): {
  on: boolean;
  toggle: () => void;
} {
  const phaseStops = usePreferencesStore((s) => s.phaseStops);
  const setPhaseStops = usePreferencesStore((s) => s.setPhaseStops);
  const stop = phaseStops.find((s) => s.phase === phase);
  const mine = stop !== undefined && scopeCovers(stop.scope, "mine");
  const theirs = stop !== undefined && scopeCovers(stop.scope, "theirs");
  const on = side === "mine" ? mine : theirs;

  const toggle = () => {
    const next = side === "mine" ? scopeFor(!mine, theirs) : scopeFor(mine, !theirs);
    if (next === null) {
      setPhaseStops(phaseStops.filter((s) => s.phase !== phase));
    } else if (stop === undefined) {
      setPhaseStops([...phaseStops, { phase, scope: next }]);
    } else {
      setPhaseStops(phaseStops.map((s) => (s.phase === phase ? { phase, scope: next } : s)));
    }
  };

  return { on, toggle };
}

/** The side whose turn is in progress, as the table shows it: your own and a
 *  teammate's turns are "mine", every other seat's "theirs". */
export function useTurnSide(): StopSide {
  return useStateDisplay().turn === "theirs" ? "theirs" : "mine";
}

/**
 * One phase tile. Two densities share the same read:
 * - `row`: the landscape-phone combat group behind the action rail's "more"
 *   control; the current tile widens to name its step.
 * - `bar`: the desktop slim bar's ten tiles (28px); the current one widens to
 *   name its step, and the single global `PhaseTick` draws the amber mark.
 *
 * Progress (mock-up `progress`): a tile is filled with a thin underline only
 * when the engine's own `steps_started_this_turn` tally reports that step
 * began at least once this turn and the step is not the current one. The
 * engine counts only steps that actually began — a skipped step is not
 * counted (CR 500.11), while CR 510.4's second combat damage step and CR
 * 514.3a's repeated cleanup step are — so a skipped combat stays unfilled, a
 * board attached mid-turn fills the steps the turn already passed, and a step
 * that already happened stays filled when an added combat moves the turn back
 * over it. Tiles later than the current step are dimmed — unless they started
 * or carry a stop.
 */
function PhaseDot({
  phase,
  density = "row",
  side,
}: {
  phase: Phase;
  density?: "row" | "bar" | "editor";
  /** The side this tile's stop is for. Omitted, it follows the turn in
   *  progress: on your turn the tiles set your stops, on an opponent's turn
   *  theirs. */
  side?: StopSide;
}) {
  const { t } = useTranslation("game");
  const tooltipId = useId();
  const currentPhase = useGameStore((s) => s.gameState?.phase);
  // The one progress authority: the engine's own count of this step begun
  // this turn. The opponent strip reads the same tally, so both renders agree.
  const startedThisTurn = useGameStore(
    (s) => s.gameState?.steps_started_this_turn?.[phase] ?? 0,
  );
  const turnSide = useTurnSide();
  const stopSide = side ?? turnSide;
  // A fixed-side row shows the turn's progress only on the side whose turn it is.
  const showsTurn = stopSide === turnSide;
  const { on: hasStop, toggle } = usePhaseStopSide(phase, stopSide);

  const isActive = showsTurn && phase === currentPhase;
  const tileIndex = PHASE_TILE_ORDER.indexOf(phase);
  const currentIndex = phaseTileIndex(currentPhase);
  const isDone = showsTurn && !isActive && startedThisTurn > 0;
  const isLater =
    showsTurn
    && !isActive
    && !isDone
    && tileIndex >= 0
    && currentPhase !== undefined
    && tileIndex > currentIndex;
  const speed = usePreferencesStore(s => s.animationSpeedMultiplier);
  const flash = usePhaseFlash(isActive, speed);
  const tooltip = getPhaseTooltip(t, phase, stopSide, hasStop, isActive);

  // The slim bar uses 28px tiles (mock-up `.tile`); the row density stays the
  // landscape phone's larger, tap-friendlier size.
  const sizing = density === "editor"
    // The stop editor's rows: the drawn tile stays 28px and never widens, and
    // each tap area reaches only halfway into the gap beside it (2px of the 4px
    // mouse gap, 6px of the 12px touch-tablet gap), so neighbouring tiles'
    // targets never overlap and a tap near an edge can't set the next stop.
    ? "h-7 w-7 rounded-[7px] p-0 before:absolute before:-inset-x-[2px] before:-inset-y-[3px] before:content-[''] touch-tablet:before:-inset-x-[6px] touch-tablet:before:-inset-y-[9px]"
    : density === "bar"
    // On a touch tablet the tap area is 44px both ways: the tiles spread to give
    // each its own half of the gap beside it, and the drawn tile stays 28px.
    // The lit tile is one width for every step name, so the bar does not move
    // as the turn goes on.
    ? `h-7 rounded-[7px] p-0 before:absolute before:-inset-[3px] before:content-[''] touch-tablet:before:-inset-[9px] ${isActive ? "w-[6.5rem] min-w-0 gap-1.5 px-2 touch-tablet:min-w-7" : "w-7"}`
    : `h-6 w-6 gap-1.5 rounded-[7px] lg:h-8 lg:p-1 ${
        isActive ? "lg:w-auto lg:min-w-8 lg:px-2" : "lg:w-8"
      }`;
  const fill = isActive
    ? "bg-cyan-950/82 text-white"
    : isDone
      ? "bg-cyan-400/10 text-cyan-200"
      : hasStop
        ? "bg-white/8 text-slate-200 hover:border-white/20 hover:text-white"
        : "bg-transparent text-slate-500 hover:border-white/10 hover:bg-white/5 hover:text-slate-200";
  const border = hasStop
    ? SIDE_BORDER_CLASS[stopSide]
    : isActive ? "border-cyan-300/45" : "border-transparent";
  const dimmed = isLater && !hasStop ? "opacity-55" : "";
  const iconClass =
    density !== "row"
      ? "h-3.5 w-3.5 shrink-0"
      : "h-3 w-3 shrink-0 lg:h-4 lg:w-4";

  return (
    <button
      type="button"
      onClick={toggle}
      onKeyDown={event => {
        if (event.key === " " || event.key === "Enter") event.stopPropagation();
      }}
      aria-label={tooltip}
      aria-describedby={tooltipId}
      aria-pressed={hasStop}
      data-phase-current={isActive ? "true" : undefined}
      data-phase-done={isDone ? "true" : undefined}
      data-phase-dimmed={isLater && !hasStop ? "true" : undefined}
      data-phase-stop={hasStop ? stopSide : undefined}
      className={`group relative flex items-center justify-center border transition-colors duration-150 ${sizing} ${border} ${fill} ${dimmed} ${flash ? "phase-tile-flash" : ""}`}
      style={flash ? { animationDuration: `${PHASE_FLASH_MS * speed}ms` } : undefined}
    >
      <PhaseIconFor phase={phase} className={iconClass} />
      {isActive && density !== "editor" && (
        <span
          aria-hidden
          className={
            density === "bar"
              ? "min-w-0 truncate text-[11px] font-bold"
              : "hidden whitespace-nowrap text-[11px] font-bold lg:inline"
          }
        >
          {t(`phaseShortName.${phase}`)}
        </span>
      )}
      {isDone && !isActive && (
        <span
          aria-hidden
          data-phase-done-underline
          className="pointer-events-none absolute inset-x-0.5 bottom-0.5 h-0.5 rounded-sm bg-cyan-400/55"
        />
      )}
      {hasStop && (
        <span
          aria-hidden
          data-phase-stop-bar
          className={`pointer-events-none absolute inset-x-0.5 -bottom-1 h-1 rounded-sm ${SIDE_BAR_CLASS[stopSide]}`}
        />
      )}
      <GameplayTooltip id={tooltipId}>
        {tooltip}
      </GameplayTooltip>
    </button>
  );
}

/** Upkeep, Draw, Main1 — the left group of the compact-height desktop's
 *  stacked row above the plate (below `lg`, and on a short desktop window, the
 *  layout is unchanged). */
export function PhaseIndicatorLeft() {
  return (
    <div className="hidden items-center gap-0.5 rounded-[10px] border border-white/10 bg-slate-950/88 px-1 py-1 lg:flex lg:px-1.5">
      {LEFT_PHASES.map((phase) => (
        <PhaseDot key={phase} phase={phase} />
      ))}
    </div>
  );
}

/** Main2, End — the right group of the compact-height desktop's stacked row. */
export function PhaseIndicatorRight() {
  return (
    <div className="hidden items-center gap-0.5 rounded-[10px] border border-white/10 bg-slate-950/88 px-1 py-1 lg:flex lg:px-1.5">
      {RIGHT_PHASES.map((phase) => (
        <PhaseDot key={phase} phase={phase} />
      ))}
    </div>
  );
}

/** The ten tiles, in step order, on the desktop slim bar. The three groups the
 *  old stacked row split into stay visually grouped: 3px between tiles and a
 *  5px spacer before Begin Combat and before the second main (mock-up
 *  `tiles`). */
const PHASE_GROUP_BREAK_BEFORE: Partial<Record<Phase, true>> = {
  BeginCombat: true,
  PostCombatMain: true,
};

export function PhaseBarTiles({ className = "" }: { className?: string } = {}) {
  return (
    <div
      data-testid="bar-phase-tiles"
      className={`flex items-center gap-1 touch-tablet:gap-[18px] ${className}`}
    >
      {PHASE_TILE_ORDER.map((phase) => (
        <Fragment key={phase}>
          {PHASE_GROUP_BREAK_BEFORE[phase] && (
            <span aria-hidden className="w-[5px]" />
          )}
          <PhaseDot phase={phase} density="bar" />
        </Fragment>
      ))}
    </div>
  );
}

/** Room for one row of the editor: eleven 28px tiles, the gaps (12px on a touch
 *  tablet) and group breaks, and the popover's padding. */
export const PHASE_STOP_EDITOR_WIDTH_PX = 472;

/**
 * Both sides' stops at once: a row of tiles for your turns and a row for
 * opponents' turns, so a stop for the other side can be set ahead of time.
 */
export function PhaseStopEditor() {
  const { t } = useTranslation("game");
  return (
    <div data-testid="phase-stop-editor" className="flex flex-col gap-1.5">
      {(["mine", "theirs"] as const).map((side) => (
        <div key={side} className="flex flex-col gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-wide text-slate-400">
            {t(side === "mine" ? "phaseStop.rowMine" : "phaseStop.rowTheirs")}
          </span>
          <div className="flex items-center gap-1 pb-1 touch-tablet:gap-[12px]">
            {PHASE_TILE_ORDER.map((phase) => (
              <Fragment key={phase}>
                {PHASE_GROUP_BREAK_BEFORE[phase] && <span aria-hidden className="w-[5px]" />}
                <PhaseDot phase={phase} density="editor" side={side} />
              </Fragment>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}

/**
 * The one phase tile the slim bar keeps when the hand area is too narrow for
 * all ten. It still carries its own stop control; the bar's overflow popover
 * exposes the other nine steps' stops.
 */
export function PhaseCurrentTile({ phase }: { phase: Phase }) {
  return <PhaseDot phase={phase} density="bar" />;
}

/** BeginCombat through EndCombat — landscape phones keep this copy in the
 *  action rail; the desktop bar renders every phase itself. */
export function CombatPhaseIndicator() {
  const isCompactHeight = useIsCompactHeight();
  return (
    <div
      data-combat-phase-indicator
      className={`${isCompactHeight ? "hidden lg:flex" : "flex"} items-center gap-0.5 rounded-[10px] border border-white/10 bg-slate-950/88 px-1 py-1 lg:px-1.5`}
    >
      {COMBAT_PHASES.map((phase) => (
        <PhaseDot key={phase} phase={phase} />
      ))}
    </div>
  );
}

/**
 * One amber tick that glides between the three phase groups. The groups live
 * in different widgets (left of the plate, beside the action dock, right of
 * the plate), so the mark is measured from whichever tile carries
 * `data-phase-current`. The measured arc plays once per phase; the coarse
 * poll only picks up geometry changes the HUD's observers cannot see.
 */
export function PhaseTick() {
  const phase = useGameStore((s) => s.gameState?.phase);
  const speed = usePreferencesStore((s) => s.animationSpeedMultiplier);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const marker = useRef<HTMLDivElement>(null);
  const prior = useRef<{ phase: Phase; left: number; top: number } | null>(null);

  useEffect(() => {
    if (!phase) {
      setPosition(null);
      prior.current = null;
      return;
    }
    const measure = () => {
      // The slim bar renders the wide and narrow tile sets together and lets a
      // container query pick one; only the displayed tile has a layout box, so
      // skip hidden candidates instead of giving up on the first.
      let rect: DOMRect | null = null;
      for (const tile of document.querySelectorAll<HTMLElement>(
        '[data-phase-current="true"]',
      )) {
        // A seat being measured at another size (useFitSeatZoom) lays its tiles out unpainted behind a still copy: the tick stays
        // where the player sees it until the seat is back.
        if (tile.closest("[data-seat-held]")) return;
        const candidate = tile.getBoundingClientRect();
        if (candidate.width > 0 && candidate.height > 0) {
          rect = candidate;
          break;
        }
      }
      if (!rect) {
        setPosition(null);
        return;
      }
      const box = rect;
      const next = { left: box.left + box.width / 2, top: box.top - 5 };
      const previous = prior.current;
      prior.current = { phase, ...next };
      if (previous && previous.phase !== phase && speed > 0 &&
        !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
        marker.current?.animate?.([
          { left: `${previous.left}px`, top: `${previous.top}px` },
          { left: `${(previous.left + next.left) / 2}px`, top: `${Math.min(previous.top, next.top) - 26}px`, offset: 0.5 },
          { left: `${next.left}px`, top: `${next.top}px` },
        ], { duration: 420 * speed, easing: "cubic-bezier(.3,.7,.3,1)" });
      }
      setPosition((previous) =>
        previous
        && Math.abs(previous.left - next.left) < 0.5
        && Math.abs(previous.top - next.top) < 0.5
          ? previous
          : next,
      );
    };

    measure();
    const frame = requestAnimationFrame(measure);
    const interval = window.setInterval(measure, 500);
    window.addEventListener("resize", measure);
    return () => {
      cancelAnimationFrame(frame);
      clearInterval(interval);
      window.removeEventListener("resize", measure);
    };
  }, [phase, speed]);

  if (!position) return null;
  return (
    <div
      aria-hidden
      ref={marker}
      className="phase-tick"
      style={{
        left: `${position.left}px`,
        top: `${position.top}px`,
      }}
    />
  );
}
