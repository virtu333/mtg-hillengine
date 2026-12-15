import type { TFunction } from "i18next";

import type { GameObject, WaitingFor } from "../../adapter/types.ts";

// mtg-hillengine fork: name who asks and what happens on a refusal, the way it
// is said at a table ("Ward on Colorstorm Stallion: pay, or Shock is
// countered"). The engine's pending effect carries its source and targets.
export function unlessPaymentTitle(
  data: Extract<WaitingFor, { type: "UnlessPayment" }>["data"],
  objects: Record<number, GameObject> | undefined,
  effect: string,
  t: TFunction<"game">,
): string {
  const pending = data.pending_effect as
    | { source_id?: number; effect?: { type?: string }; targets?: Array<{ Object?: number }> }
    | undefined;
  const source = pending?.source_id != null ? objects?.[pending.source_id] : undefined;
  if (source && pending?.effect?.type === "Counter") {
    const targetId = data.affected_object ?? pending.targets?.find((target) => target.Object != null)?.Object;
    const target = targetId != null ? objects?.[targetId] : undefined;
    return t("gamePage.unlessPayment.counterTitle", {
      source: source.name,
      target: target?.name ?? t("gamePage.unlessPayment.theSpell"),
    });
  }
  // A full sentence from the card already says "unless ... pays".
  if (data.effect_description && /[.!]$/.test(data.effect_description.trim())) {
    return source ? `${source.name}: ${effect}` : effect;
  }
  return t("gamePage.unlessPayment.title", { effect });
}

