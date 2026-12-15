import { useEffect, useState } from "react";

import type { GameState } from "../../adapter/types.ts";
import { stackEntrySource } from "./stackHighlights.ts";

/**
 * The name of the spell or ability being resolved, for a prompt's title
 * ("Ponder: scry 2"). It has left the stack while its choices are made.
 */
export function resolvingSourceName(state: GameState | null | undefined): string | null {
  const entry = state?.resolving_stack_entry;
  if (!entry) return null;
  const face = state.objects[entry.id] ?? state.objects[stackEntrySource(entry) ?? -1];
  return face?.name || null;
}

/**
 * A full-table prompt (scry, search) can be set aside to look at the hand and
 * board it is about; `key` resets it for each new prompt.
 */
export function usePromptPeek(key: string): [boolean, (peeking: boolean) => void] {
  const [peeking, setPeeking] = useState(false);
  useEffect(() => setPeeking(false), [key]);
  return [peeking, setPeeking];
}

/** What stays on screen while the player looks at the table. */
export function PromptPeekBar({ title, onBack }: { title: string; onBack: () => void }) {
  return (
    <div className="tt-peekbar" role="dialog" aria-label={title}>
      <div className="tt-prompt">
        {title}
        <button type="button" className="tt-pbtn go" onClick={onBack}>
          Back to the choice
        </button>
      </div>
    </div>
  );
}

/** The link in a prompt that sets it aside. */
export function SeeTableButton({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className="tt-link tt-seetable" onClick={onClick}>
      See the table
    </button>
  );
}
