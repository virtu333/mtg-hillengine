import { useMemo } from "react";

import type { GameObject, ObjectId, PlayerId, StackEntry } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { renderDescription } from "../../utils/description.ts";
import { getWaitingForObjectChoiceIds } from "../../viewmodel/gameStateView.ts";
import { CardFace } from "./CardFace.tsx";
import { TableCard } from "./TableCard.tsx";
import { stackEntrySource } from "./stackHighlights.ts";
import { useTableStore } from "./tableStore.ts";
import { RichLabel } from "../mana/RichLabel.tsx";

/** Room kept clear under the stack for the action button and its pills. */
const BOTTOM_CLEAR = 170;
const STAGE_H = 900;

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
 * on the board. Grouping of identical triggers is the engine's. When a prompt
 * can name a stack object (a counterspell, Tidebinder, a retarget), legal
 * entries get the gold ring and a click chooses them.
 */
export function StackColumn({ top, nameOf }: StackColumnProps) {
  const stack = useGameStore((s) => s.gameState?.stack);
  const objects = useGameStore((s) => s.gameState?.objects);
  const groups = useGameStore((s) => s.gameState?.derived?.stack_display_groups);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  const revealedByEntry = useGameStore((s) => s.gameState?.derived?.stack_revealed_cards);
  const setStackFocus = useTableStore((s) => s.setStackFocus);
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  const choices = useMemo(
    () => new Set<ObjectId>(canAct ? getWaitingForObjectChoiceIds(waitingFor) : []),
    [canAct, waitingFor],
  );

  const rows = useMemo(() => {
    if (!stack || stack.length === 0) return [];
    const byId = new Map(stack.map((e) => [e.id, e]));
    const ordered: { entry: StackEntry; count: number; members: ObjectId[] }[] = groups && groups.length
      ? groups
          .map((g) => ({ entry: byId.get(g.representative)!, count: g.count, members: g.member_ids }))
          .filter((r) => r.entry)
      : stack.map((entry) => ({ entry, count: 1, members: [entry.id] }));
    // Both lists run bottom to top; show the top first.
    return [...ordered].reverse();
  }, [stack, groups]);

  if (rows.length === 0) return null;

  return (
    <div className="tt-stack" style={{ top, maxHeight: STAGE_H - top - BOTTOM_CLEAR }} aria-label="Stack">
      {rows.map(({ entry, count, members }, index) => {
        const detail = details?.[String(entry.id)];
        const source = stackEntrySource(entry);
        const face: GameObject | undefined = objects?.[entry.id] ?? (source != null ? objects?.[source] : undefined);
        const who = nameOf(entry.controller);
        const targets = (detail?.targets ?? []).map((t) => t.label).filter(Boolean);
        const isSpell = entry.kind.type === "Spell";
        const description = detail?.ability_description
          ? renderDescription(detail.ability_description, detail.source_name ?? face?.name ?? "it")
          : null;
        // CR 701.20a: names the engine keeps revealed with this entry (a card
        // revealed to cast it), so they stay readable while it waits.
        const revealed = revealedByEntry?.[String(entry.id)] ?? [];
        const targetText = targets.length ? ` · targets ${targets.join(", ")}` : "";
        const revealedText = revealed.length ? ` · revealed ${revealed.join(", ")}` : "";
        // An ability's targets lead, so the shortening only ever cuts its rules text.
        const line = isSpell
          ? `${who}${targetText}${revealedText}`
          : shorten(`${who}${targetText}${revealedText} · ${description ?? detail?.kind_label ?? "Ability"}`, 110);
        const isTop = index === 0;
        // A grouped entry answers for its first legal member, as Phase's stack does.
        const choiceId = members.find((id) => choices.has(id)) ?? (choices.has(entry.id) ? entry.id : null);
        const choose = choiceId == null
          ? undefined
          : () => void dispatchAction({ type: "ChooseTarget", data: { target: { Object: choiceId } } });
        const focus = {
          onMouseEnter: () => setStackFocus(entry.id),
          onMouseLeave: () => setStackFocus(null),
        };
        return (
          <div key={entry.id} className="tt-sitem" {...focus}>
            {isSpell && face ? (
              <TableCard
                obj={face}
                size={isTop ? "lg" : "md"}
                faceSize="normal"
                bare
                count={count}
                marks={choose ? ["tgt"] : undefined}
                onClick={choose}
              />
            ) : (
              <button
                type="button"
                className={`tt-strip-art${choose ? " tt-tgt" : ""}`}
                data-motion-key={`ability:${entry.id}`}
                data-motion-from={source ?? undefined}
                aria-label={choose ? `Target ${detail?.source_name ?? "ability"}` : (detail?.source_name ?? "Ability")}
                onClick={choose}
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
            <RichLabel text={line} size="xs" className={`tt-sline${isTop ? " top" : ""}`} />
          </div>
        );
      })}
    </div>
  );
}
