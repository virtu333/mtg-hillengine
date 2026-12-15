import { useMemo } from "react";

import type { GameLogEntry, PlayerId } from "../../adapter/types.ts";
import { getPlayerDisplayName } from "../../stores/multiplayerStore.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { agreeWithYou } from "../../viewmodel/agreeWithYou.ts";
import { logPresentation } from "../../viewmodel/logFormatting.ts";
import { RichLabel } from "../mana/RichLabel.tsx";

/** One log entry as plain text, from the viewer's side ("You cast", not "You casts"). */
export function entryText(entry: GameLogEntry, viewer: PlayerId): string {
  let out = "";
  entry.segments.forEach((segment, i) => {
    const previous = entry.segments[i - 1];
    const followsYou = previous?.type === "PlayerName" && previous.value.player_id === viewer;
    switch (segment.type) {
      case "Text":
        out += followsYou ? agreeWithYou(segment.value) : segment.value;
        break;
      case "CardName":
        out += segment.value.name;
        break;
      case "PlayerName":
        out += getPlayerDisplayName(segment.value.player_id, viewer);
        break;
      case "Number":
        out += String(segment.value);
        break;
      case "Mana":
      case "Keyword":
        out += segment.value;
        break;
      case "Zone":
        out += segment.value.toLowerCase();
        break;
    }
  });
  return out.trim();
}

/**
 * What just changed: the latest public entry the engine marks essential or
 * context (a discard, a reveal, counters, an activation), never a step
 * change or a detail line, so routine passes and steps don't replace it.
 * Click opens the full log.
 */
export function eventLineEntry(log: readonly GameLogEntry[]): GameLogEntry | null {
  for (let i = log.length - 1; i >= 0; i--) {
    const p = logPresentation(log[i]);
    if (p.visibility !== "Public" || p.boundary === "Phase") continue;
    if (p.importance === "Essential" || p.importance === "Context") return log[i];
  }
  return null;
}

export function EventLine({ viewer, top }: { viewer: PlayerId; top: number }) {
  const log = useGameStore((s) => s.logHistory);
  const toggleLog = useUiStore((s) => s.toggleLogPanel);
  const text = useMemo(() => {
    const entry = eventLineEntry(log);
    return entry ? entryText(entry, viewer) : "";
  }, [log, viewer]);
  if (!text) return null;
  return (
    <button
      type="button"
      className="tt-event"
      style={{ top, textAlign: "left", background: "transparent", border: 0, padding: 0 }}
      onClick={toggleLog}
      title="Open the log"
    >
      <RichLabel text={text} size="xs" />
    </button>
  );
}
