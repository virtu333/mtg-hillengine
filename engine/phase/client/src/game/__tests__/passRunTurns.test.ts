import fc from "fast-check";
import { describe, expect, it } from "vitest";

import type { GameState, Phase } from "../../adapter/types.ts";
import { passRunCovers, usePassRun } from "../passRun.ts";

/**
 * "Pass all" (held pass on an empty stack): it keeps passing across turn
 * ends while the opponent does nothing, and hands the player back their own
 * turn at its first main phase, or the opponent's first spell, whichever
 * comes first. Checked over every start point in a run of turns.
 */

const PHASES: Phase[] = [
  "Untap", "Upkeep", "Draw", "PreCombatMain", "BeginCombat", "DeclareAttackers",
  "DeclareBlockers", "CombatDamage", "EndCombat", "PostCombatMain", "End", "Cleanup",
];
const ME = 0;
const THEM = 1;

interface Window { turn: number; active: number; phase: Phase; theirSpell: boolean }

function timeline(turns: number, firstActive: number, spellAt: number | null): Window[] {
  const out: Window[] = [];
  for (let t = 1; t <= turns; t++) {
    for (const phase of PHASES) {
      out.push({ turn: t, active: (firstActive + t - 1) % 2, phase, theirSpell: out.length === spellAt });
    }
  }
  return out;
}

function stateAt(w: Window): GameState {
  return {
    turn_number: w.turn,
    active_player: w.active,
    phase: w.phase,
    stack: w.theirSpell ? [{ id: 900, controller: THEM }] : [],
  } as unknown as GameState;
}

describe("a held pass across turns", () => {
  it("stops at the opponent's first spell or the player's own next first main phase", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 0, max: 1 }),
        fc.integer({ min: 0, max: 4 * PHASES.length - 1 }),
        fc.option(fc.integer({ min: 0, max: 6 * PHASES.length - 1 }), { nil: null }),
        (firstActive, start, spellAt) => {
          const windows = timeline(6, firstActive, spellAt);
          const from = windows[start];
          // Started on an empty stack, as a held pass with nothing on it is.
          usePassRun.getState().start("turn", stateAt({ ...from, theirSpell: false }));
          const run = usePassRun.getState().run!;

          // Where the player expects it to stop: their own main 1 that is
          // still to come (this turn's, if the run began before it), or the
          // opponent's spell if that comes first.
          const startedBeforeOwnMain1 = from.active === ME && PHASES.indexOf(from.phase) < PHASES.indexOf("PreCombatMain");
          const ownMain = windows.findIndex((w, i) => i > start && w.active === ME && w.phase === "PreCombatMain"
            && (w.turn > from.turn || startedBeforeOwnMain1));
          const spell = windows.findIndex((w, i) => i > start && w.theirSpell);
          const expected = [ownMain, spell].filter((i) => i >= 0).reduce((a, b) => Math.min(a, b), Infinity);

          const stop = windows.findIndex((w, i) => i > start && !passRunCovers(run, stateAt(w), ME, false));
          expect(stop === -1 ? Infinity : stop).toBe(expected);
        },
      ),
    );
  });

  it("a Shift run (pass the turn even if they act) still ends with its turn", () => {
    const windows = timeline(2, ME, PHASES.indexOf("End"));
    usePassRun.getState().start("always", stateAt({ ...windows[3], theirSpell: false }));
    const run = usePassRun.getState().run!;
    expect(passRunCovers(run, stateAt(windows[PHASES.indexOf("End")]), ME, false)).toBe(true);
    expect(passRunCovers(run, stateAt(windows[PHASES.length]), ME, false)).toBe(false);
  });
});
