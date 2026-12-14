import { useMemo } from "react";

import type { GameObject, PlayerId, StackEntry } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { renderDescription } from "../../utils/description.ts";
import { CardFace } from "./CardFace.tsx";
import { TableCard } from "./TableCard.tsx";
import { stackEntrySource } from "./stackHighlights.ts";
import { useTableStore } from "./tableStore.ts";

interface StackColumnProps {
  top: number;
  nameOf: (player: PlayerId) => string;
}

function shorten(text: string, max = 90): string {
  return text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
}

/**
 * The stack, top first, down the right edge. Spells are cards; abilities are
 * an art strip with one line. Hovering an entry rings its source and targets
 * on the board. Grouping of identical triggers is the engine's.
 */
export function StackColumn({ top, nameOf }: StackColumnProps) {
  const stack = useGameStore((s) => s.gameState?.stack);
  const objects = useGameStore((s) => s.gameState?.objects);
  const groups = useGameStore((s) => s.gameState?.derived?.stack_display_groups);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  const setStackFocus = useTableStore((s) => s.setStackFocus);
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);

  const rows = useMemo(() => {
    if (!stack || stack.length === 0) return [];
    const byId = new Map(stack.map((e) => [e.id, e]));
    const ordered: { entry: StackEntry; count: number }[] = groups && groups.length
      ? groups.map((g) => ({ entry: byId.get(g.representative)!, count: g.count })).filter((r) => r.entry)
      : stack.map((entry) => ({ entry, count: 1 }));
    // Both lists run bottom to top; show the top first.
    return [...ordered].reverse();
  }, [stack, groups]);

  if (rows.length === 0) return null;

  return (
    <div className="tt-stack" style={{ top }} aria-label="Stack">
      {rows.map(({ entry, count }, index) => {
        const detail = details?.[String(entry.id)];
        const source = stackEntrySource(entry);
        const face: GameObject | undefined = objects?.[entry.id] ?? (source != null ? objects?.[source] : undefined);
        const who = nameOf(entry.controller);
        const targets = (detail?.targets ?? []).map((t) => t.label).filter(Boolean);
        const isSpell = entry.kind.type === "Spell";
        const description = detail?.ability_description
          ? renderDescription(detail.ability_description, detail.source_name ?? face?.name ?? "it")
          : null;
        const line = isSpell
          ? `${who}${targets.length ? ` · targets ${targets.join(", ")}` : ""}`
          : shorten(`${who} · ${description ?? detail?.kind_label ?? "Ability"}`);
        const isTop = index === 0;
        const focus = {
          onMouseEnter: () => setStackFocus(entry.id),
          onMouseLeave: () => setStackFocus(null),
        };
        return (
          <div key={entry.id} className="tt-sitem" {...focus}>
            {isSpell && face ? (
              <TableCard obj={face} size={isTop ? "lg" : "md"} faceSize="normal" bare count={count} />
            ) : (
              <button
                type="button"
                className="tt-strip-art"
                data-motion-key={`ability:${entry.id}`}
                data-motion-from={source ?? undefined}
                aria-label={detail?.source_name ?? "Ability"}
                onMouseEnter={() => face && peek(face.id, [description ?? ""].filter(Boolean))}
                onMouseLeave={() => face && unpeek(face.id)}
              >
                {face && <CardFace obj={face} size="normal" />}
                <span>
                  {detail?.source_name ?? face?.name ?? "Ability"}
                  {count > 1 ? ` ×${count}` : ""}
                </span>
              </button>
            )}
            <span className={`tt-sline${isTop ? " top" : ""}`}>{line}</span>
          </div>
        );
      })}
    </div>
  );
}
