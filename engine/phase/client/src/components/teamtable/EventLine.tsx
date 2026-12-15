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
 * What just changed: the latest entry the engine marks essential, so routine
 * passes and steps never replace it. Click opens the full log.
 */
export function EventLine({ viewer, top }: { viewer: PlayerId; top: number }) {
  const log = useGameStore((s) => s.logHistory);
  const toggleLog = useUiStore((s) => s.toggleLogPanel);
  const text = useMemo(() => {
    for (let i = log.length - 1; i >= 0; i--) {
      const entry = log[i];
      const p = logPresentation(entry);
      if (p.importance === "Essential" && p.visibility === "Public") return entryText(entry, viewer);
    }
    return "";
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
