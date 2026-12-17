import fc from "fast-check";
import { describe, expect, it } from "vitest";

import type { GameState, Phase } from "../../adapter/types.ts";
import { passRunCovers, usePassRun } from "../passRun.ts";

/**
 * "Pass all" (held pass on an empty stack): it keeps passing across turn
 * ends while the opponent does nothing, and hands the player back their own
 * turn at its first main phase, or the opponent's first spell, whichever
 * comes first. Checked over every start point in a run of turns. Both it and
 * the Shift run (to end of turn, even if they act) also stop at a step the
 * player marked for one turn on the step bar, unless the run began there.
 */

const PHASES: Phase[] = [
  "Untap", "Upkeep", "Draw", "PreCombatMain", "BeginCombat", "DeclareAttackers",
  "DeclareBlockers", "CombatDamage", "EndCombat", "PostCombatMain", "End", "Cleanup",
];
const ME = 0;
const THEM = 1;

/** `myTrigger`: the player's own trigger is on the stack (a step's "at the beginning of" trigger, there before its first priority). */
interface Window { turn: number; active: number; phase: Phase; theirSpell: boolean; myTrigger: boolean }

function timeline(turns: number, firstActive: number, spellAt: number | null, triggerAt: number | null = null): Window[] {
  const out: Window[] = [];
  for (let t = 1; t <= turns; t++) {
    for (const phase of PHASES) {
      out.push({ turn: t, active: (firstActive + t - 1) % 2, phase, theirSpell: out.length === spellAt, myTrigger: out.length === triggerAt });
    }
  }
  return out;
}

/** `once`: the window whose step the player marked for its turn alone (the engine holds it as an OnlyTurn stop). */
function stateAt(w: Window, once: Window | null = null): GameState {
  return {
    turn_number: w.turn,
    active_player: w.active,
    phase: w.phase,
    stack: [
      ...(w.myTrigger ? [{ id: 901, controller: ME }] : []),
      ...(w.theirSpell ? [{ id: 900, controller: THEM }] : []),
    ],
    phase_stops: once ? { [ME]: [{ phase: once.phase, scope: { OnlyTurn: { turn_number: once.turn } } }] } : {},
  } as unknown as GameState;
}

describe("a held pass across turns", () => {
  it("stops at the opponent's first spell or the player's own next first main phase", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 0, max: 1 }),
        fc.integer({ min: 0, max: 4 * PHASES.length - 1 }),
        fc.option(fc.integer({ min: 0, max: 6 * PHASES.length - 1 }), { nil: null }),
        fc.option(fc.integer({ min: 0, max: 6 * PHASES.length - 1 }), { nil: null }),
        fc.option(fc.integer({ min: 0, max: 6 * PHASES.length - 1 }), { nil: null }),
        (firstActive, start, spellAt, onceAt, triggerAt) => {
          const windows = timeline(6, firstActive, spellAt, triggerAt);
          const from = windows[start];
          const once = onceAt == null ? null : windows[onceAt];
          // Started on an empty stack, as a held pass with nothing on it is.
          const begun = { ...from, theirSpell: false, myTrigger: false };
          usePassRun.getState().start("turn", stateAt(begun, once));
          const run = usePassRun.getState().run!;
          // It covers the window it began in, even on a step marked for this turn.
          expect(passRunCovers(run, stateAt(begun, once), ME, false)).toBe(true);

          // Where the player expects it to stop: their own main 1 that is
          // still to come (this turn's, if the run began before it), or the
          // opponent's spell if that comes first.
          const startedBeforeOwnMain1 = from.active === ME && PHASES.indexOf(from.phase) < PHASES.indexOf("PreCombatMain");
          const ownMain = windows.findIndex((w, i) => i > start && w.active === ME && w.phase === "PreCombatMain"
            && (w.turn > from.turn || startedBeforeOwnMain1));
          const spell = windows.findIndex((w, i) => i > start && w.theirSpell);
          // The marked step, if it is still to come (and not the step it began
          // in), whatever is on the stack there: the player's own trigger
          // alone does not stop the run anywhere else.
          const marked = onceAt != null && onceAt > start && !(once!.turn === from.turn && once!.phase === from.phase) ? onceAt : -1;
          const expected = [ownMain, spell, marked].filter((i) => i >= 0).reduce((a, b) => Math.min(a, b), Infinity);

          const stop = windows.findIndex((w, i) => i > start && !passRunCovers(run, stateAt(w, once), ME, false));
          expect(stop === -1 ? Infinity : stop).toBe(expected);
        },
      ),
    );
  });

  it("a Shift run passes their spells and stops at the end of its turn or a step marked for this turn", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 0, max: 1 }),
        fc.integer({ min: 0, max: 3 * PHASES.length - 1 }),
        fc.option(fc.integer({ min: 0, max: 4 * PHASES.length - 1 }), { nil: null }),
        fc.option(fc.integer({ min: 0, max: 4 * PHASES.length - 1 }), { nil: null }),
        fc.option(fc.integer({ min: 0, max: 4 * PHASES.length - 1 }), { nil: null }),
        (firstActive, start, spellAt, onceAt, triggerAt) => {
          const windows = timeline(4, firstActive, spellAt, triggerAt);
          const from = windows[start];
          const once = onceAt == null ? null : windows[onceAt];
          const begun = { ...from, theirSpell: false, myTrigger: false };
          usePassRun.getState().start("always", stateAt(begun, once));
          const run = usePassRun.getState().run!;
          // It covers the window it began in, even on a step marked for this turn.
          expect(passRunCovers(run, stateAt(begun, once), ME, false)).toBe(true);
          const turnEnd = windows.findIndex((w) => w.turn > from.turn);
          // The marked step's first window, with anything on the stack (V0.9
          // review: the player's own end-step trigger is there before it).
          const marked = onceAt != null && onceAt > start && !(once!.turn === from.turn && once!.phase === from.phase) ? onceAt : -1;
          const expected = [turnEnd, marked].filter((i) => i >= 0).reduce((a, b) => Math.min(a, b), Infinity);
          const stop = windows.findIndex((w, i) => i > start && !passRunCovers(run, stateAt(w, once), ME, false));
          expect(stop).toBe(expected);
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
