import { useEffect, useState } from "react";

import type { WaitingFor } from "../../adapter/types.ts";
import { promptOwner } from "../../config/promptOwner.ts";
import { setTeamTableChoice } from "../../config/teamTable.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { gameNotesKey } from "./GameNotes.tsx";

/** How long a prompt may wait on the player with nothing on screen to answer it. */
export const STUCK_AFTER_MS = 5000;
const RECHECK_MS = 2000;


/**
 * Anything on screen that answers a prompt: Phase's dialogs and overlays, the
 * table's own prompt screens, and cards the prompt lets the player pick.
 */
const CONTROL_SELECTOR = [
  "[role=dialog]",
  "[role=alertdialog]",
  ".tt-scrim",
  ".tt-sb",
  ".tt-tgt",
  ".tt-pick",
  ".tt-can",
  ".tt-pay",
].join(", ");

function visible(el: Element): boolean {
  const box = el.getBoundingClientRect();
  return box.width > 0 && box.height > 0;
}

/**
 * True when the page shows something that can answer the current prompt:
 * one of the controls above, or any enabled button outside the table. Phase
 * draws several prompts as plain panels next to the table (pay-or-be-countered,
 * for one), so a button outside `.tt` counts as an answer.
 */
export function hasPromptControl(root: ParentNode = document): boolean {
  if ([...root.querySelectorAll(CONTROL_SELECTOR)].some(visible)) return true;
  // The log panel's own buttons (copy, close, filters) answer nothing.
  return [...root.querySelectorAll("button:not([disabled])")].some((b) => !b.closest(".tt, .tt-stuck, [data-game-log]") && visible(b));
}

/** Prompts the watchdog looks at: one the player must answer that isn't a board prompt. */
export function watchedPrompt(waitingFor: WaitingFor | null | undefined, canAct: boolean): string | null {
  // Board prompts and the result screen are always answerable on the table.
  if (!canAct || !waitingFor || promptOwner(waitingFor) === "board" || waitingFor.type === "GameOver") return null;
  return waitingFor.type;
}

function report(prompt: string, waitedMs: number): void {
  // Best effort: the team's workspace keeps these for the "no hangs" check.
  void fetch("/api/auth/table-reports", {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ prompt, waited: waitedMs / 1000, key: gameNotesKey() ?? undefined, table: "new" }),
    keepalive: true,
  }).catch(() => {});
}

/**
 * Hang watchdog. When a prompt has waited on the player for a few seconds
 * and nothing on screen can answer it, the table says so, offers Phase's
 * table (which draws every prompt), and reports the prompt to the workspace
 * once. It reads the page, never the engine's state, so it catches whatever
 * the table forgot to draw.
 */
export function StuckPrompt() {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  const prompt = watchedPrompt(waitingFor, canAct);
  const [stuck, setStuck] = useState(false);

  useEffect(() => {
    setStuck(false);
    if (!prompt) return;
    const since = performance.now();
    let reported = false;
    let timer: number;
    const check = () => {
      const none = !hasPromptControl();
      setStuck(none);
      if (none && !reported) {
        reported = true;
        report(prompt, performance.now() - since);
      }
      timer = window.setTimeout(check, RECHECK_MS);
    };
    timer = window.setTimeout(check, STUCK_AFTER_MS);
    return () => window.clearTimeout(timer);
    // A new prompt object (even of the same kind) starts a new wait.
  }, [prompt, waitingFor]);

  if (!stuck) return null;
  return (
    <div className="tt-stuck" role="status">
      <span>Nothing here answers this prompt.</span>
      <button type="button" className="tt-pill" onClick={() => setTeamTableChoice("phase")}>
        Switch to the basic table
      </button>
    </div>
  );
}
