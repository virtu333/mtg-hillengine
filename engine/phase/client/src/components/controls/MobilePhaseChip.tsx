import { useState } from "react";
import { useTranslation } from "react-i18next";

import type { Phase } from "../../adapter/types";
import { useSeatColor } from "../../hooks/useSeatColor.ts";
import { useGameStore } from "../../stores/gameStore";
import { DialogShell } from "../modal/DialogShell.tsx";
import { PhaseIconFor } from "./phaseIcons.tsx";
import {
  PHASE_KEY,
  PHASE_TILE_ORDER,
  SIDE_BAR_CLASS,
  type StopSide,
  usePhaseStopSide,
  useTurnSide,
} from "./PhaseStopBar.tsx";

/**
 * Compact persistent phase display for mobile, where the desktop PhaseDot
 * strips are hidden (their 24px stop-toggle targets are untappable and crowd
 * the HUD). Splits the dots' two jobs across a disclosure: the chip shows the
 * current phase (icon + name, seat-color dot for whose turn), and tapping it
 * opens the phase-stop sheet with full-size per-step stop controls.
 *
 * `compact` (short landscape screens) swaps the spaced-out uppercase name for
 * its short form ("Main 1") so the action rail fits beside the player HUD. The
 * accessible name always carries the name on screen, so speech input can say
 * what the chip shows.
 */
export function MobilePhaseChip({
  className,
  compact = false,
}: { className?: string; compact?: boolean } = {}) {
  const { t } = useTranslation("game");
  const [sheetOpen, setSheetOpen] = useState(false);
  const phase = useGameStore((s) => s.gameState?.phase);
  const activePlayer = useGameStore((s) => s.gameState?.active_player);
  const turnSide = useTurnSide();
  // Unconditional hook call (before the early return); resolves NEUTRAL for
  // an absent player, which is never rendered thanks to the guard below.
  const turnSeatColor = useSeatColor(activePlayer);

  if (phase === undefined) return null;


  const phaseLabel = compact ? t(`phaseShortName.${phase}`) : t(`phaseName.${phase}`);

  return (
    <>
      <button
        type="button"
        onClick={() => setSheetOpen(true)}
        // Enter and Space belong to this control while it has focus; the
        // global pass shortcut must not also fire.
        onKeyDown={(event) => {
          if (event.key === " " || event.key === "Enter") event.stopPropagation();
        }}
        aria-label={t("phaseStop.chipAria", { phase: phaseLabel })}
        aria-haspopup="dialog"
        aria-expanded={sheetOpen}
        className={`relative flex shrink-0 items-center justify-center gap-1.5 whitespace-nowrap rounded-full border border-cyan-400/20 bg-slate-950/64 py-1 text-[10px] font-semibold text-slate-300 ring-1 ring-cyan-400/15 backdrop-blur-xl transition-all duration-200 hover:border-cyan-300/40 hover:text-white hover:ring-cyan-300/30 ${compact ? "px-2 tracking-wide" : "px-3 uppercase tracking-[0.18em]"} ${className ?? ""}`}
      >
        {/* Seat-color dot: whose turn it is, mirroring the HUD plate's
            dot+label identity convention. */}
        <span
          aria-hidden
          className="h-1.5 w-1.5 shrink-0 rounded-full"
          style={{ backgroundColor: turnSeatColor }}
        />
        <span aria-hidden className="text-cyan-300 [&>svg]:h-3 [&>svg]:w-3">
          <PhaseIconFor phase={phase} />
        </span>
        <span>{phaseLabel}</span>
        {phase !== "Untap" && <CurrentStopMark phase={phase} side={turnSide} />}
      </button>
      {sheetOpen && <PhaseStopSheet onClose={() => setSheetOpen(false)} />}
    </>
  );
}

/** Full-turn phase list with per-step auto-pass stop controls, at touch-size
 *  targets. The scope is shown as visible text (not a hover tooltip, which
 *  doesn't exist on touch) so cycling a row is self-explanatory. */
function PhaseStopSheet({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation("game");
  return (
    <DialogShell
      title={t("phaseStop.sheetTitle")}
      subtitle={t("phaseStop.sheetSubtitle")}
      size="sm"
      onClose={onClose}
    >
      <ul className="flex flex-col px-2 py-2">
        {/* Untap grants no priority (CR 502.4), so it cannot hold a stop: the
            sheet names it as information, then lists every step that can. */}
        <li className="px-3 py-2 text-sm text-slate-400">{t("phaseStop.untapLabel")} — {t("phaseStop.untapDescription")}</li>
        {PHASE_TILE_ORDER.map((phase) => (
          <PhaseStopRow key={phase} phase={phase} />
        ))}
      </ul>
    </DialogShell>
  );
}

/** The chip's stop mark: shown only when the current step has a stop on the
 *  side whose turn it is, in that side's colour, like the desktop tile. */
function CurrentStopMark({ phase, side }: { phase: Phase; side: StopSide }) {
  const { on } = usePhaseStopSide(phase, side);
  if (!on) return null;
  return (
    <span
      aria-hidden
      className={`absolute -bottom-0.5 left-1/2 h-1 w-1 -translate-x-1/2 rounded-full ${SIDE_BAR_CLASS[side]}`}
    />
  );
}

function PhaseStopRow({ phase }: { phase: Phase }) {
  const { t } = useTranslation("game");
  const currentPhase = useGameStore((s) => s.gameState?.phase);
  const isActive = phase === currentPhase;
  const key = PHASE_KEY[phase];

  return (
    <li
      className={`flex w-full items-center gap-3 rounded-[10px] border px-3 py-2 ${
        isActive ? "border-cyan-300/45 bg-cyan-950/60" : "border-transparent"
      }`}
    >
      <span
        aria-hidden
        className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-[7px] border ${
          isActive
            ? "border-cyan-300/45 bg-cyan-950/82 text-white"
            : "border-white/10 bg-white/5 text-slate-400"
        } [&>svg]:h-3.5 [&>svg]:w-3.5`}
      >
        <PhaseIconFor phase={phase} />
      </span>
      <span className="min-w-0 flex-1 truncate text-sm font-medium text-slate-100">
        {t(`phaseStop.${key}Label`)}
      </span>
      <SideToggle phase={phase} side="mine" />
      <SideToggle phase={phase} side="theirs" />
    </li>
  );
}

const SIDE_PILL_ON: Record<StopSide, string> = {
  mine: "border-emerald-400/50 bg-emerald-400/15 text-emerald-200",
  theirs: "border-rose-400/50 bg-rose-400/15 text-rose-200",
};

function SideToggle({ phase, side }: { phase: Phase; side: StopSide }) {
  const { t } = useTranslation("game");
  const { on, toggle } = usePhaseStopSide(phase, side);
  const label = t(`phaseStop.${PHASE_KEY[phase]}Label`);
  const sideLabel = t(side === "mine" ? "phaseStop.rowMine" : "phaseStop.rowTheirs");
  return (
    <button
      type="button"
      onClick={toggle}
      aria-pressed={on}
      aria-label={`${label}, ${sideLabel}`}
      className={`min-h-9 shrink-0 rounded-full border px-3 text-[11px] font-semibold ${
        on ? SIDE_PILL_ON[side] : "border-white/10 text-slate-500 hover:text-slate-300"
      }`}
    >
      {t(side === "mine" ? "phaseStop.sideShortMine" : "phaseStop.sideShortTheirs")}
    </button>
  );
}
