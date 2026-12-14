import { create } from "zustand";
import { persist } from "zustand/middleware";

import type { MotionLevel } from "./timing.ts";

/**
 * Motion and sound settings for the team table, kept on this device.
 * `level` null means "not chosen": full motion, or reduced when the system
 * asks for less motion.
 */
interface MotionPrefsState {
  level: MotionLevel | null;
  sounds: boolean;
  setLevel: (level: MotionLevel) => void;
  setSounds: (on: boolean) => void;
}

export const useMotionPrefs = create<MotionPrefsState>()(
  persist(
    (set) => ({
      level: null,
      sounds: false,
      setLevel: (level) => set({ level }),
      setSounds: (sounds) => set({ sounds }),
    }),
    { name: "hill-table-motion", version: 1 },
  ),
);

function systemPrefersReducedMotion(): boolean {
  return typeof window !== "undefined"
    && typeof window.matchMedia === "function"
    && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** The level in force: the player's choice, else full unless the system asks for less. */
export function effectiveMotionLevel(chosen: MotionLevel | null = useMotionPrefs.getState().level): MotionLevel {
  if (chosen) return chosen;
  return systemPrefersReducedMotion() ? "reduced" : "full";
}

export function useMotionLevel(): MotionLevel {
  const chosen = useMotionPrefs((s) => s.level);
  return effectiveMotionLevel(chosen);
}
