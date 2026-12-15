import type { TFunction } from "i18next";

import type { GameObject, StackEntry, WaitingFor } from "../../adapter/types.ts";
import { stackEntrySource } from "../teamtable/stackHighlights.ts";

// mtg-hillengine fork: name who asks and what happens on a refusal, the way it
// is said at a table ("Ward on Colorstorm Stallion: pay, or Shock is
// countered"). The engine's pending effect carries its source and targets.
export function unlessPaymentTitle(
  data: Extract<WaitingFor, { type: "UnlessPayment" }>["data"],
  objects: Record<number, GameObject> | undefined,
  effect: string,
  t: TFunction<"game">,
  stack: readonly StackEntry[] = [],
): string {
  const pending = data.pending_effect as
    | { source_id?: number; effect?: { type?: string }; targets?: Array<{ Object?: number }> }
    | undefined;
  const source = pending?.source_id != null ? objects?.[pending.source_id] : undefined;
  if (source && pending?.effect?.type === "Counter") {
    const targetId = data.affected_object ?? pending.targets?.find((target) => target.Object != null)?.Object;
    return t("gamePage.unlessPayment.counterTitle", {
      source: source.name,
      target: counterTargetName(targetId, objects, stack) ?? t("gamePage.unlessPayment.theSpell"),
    });
  }
  // A full sentence from the card already says "unless ... pays".
  if (data.effect_description && /[.!]$/.test(data.effect_description.trim())) {
    return source ? `${source.name}: ${effect}` : effect;
  }
  return t("gamePage.unlessPayment.title", { effect });
}


/** A spell by its name; an ability (ward also answers those) by its source's. */
function counterTargetName(
  targetId: number | undefined,
  objects: Record<number, GameObject> | undefined,
  stack: readonly StackEntry[],
): string | null {
  if (targetId == null) return null;
  const entry = stack.find((item) => item.id === targetId);
  if (entry && entry.kind.type !== "Spell") {
    const source = stackEntrySource(entry);
    const name = source != null ? objects?.[source]?.name : undefined;
    return name ? `${name}'s ability` : null;
  }
  return objects?.[targetId]?.name ?? null;
}
