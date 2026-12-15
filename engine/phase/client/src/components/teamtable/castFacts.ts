import type { StackEntryDisplay, StackPaidFactView } from "../../adapter/types.ts";

/**
 * What a caster announces with a spell (CR 601.2b-f), as short words for the
 * stack: "X=2", "kicked", "evoked", "bargained", "gift promised",
 * "replicated ×2". Mana spent and colours are left out; they are not choices
 * the opponent reacts to.
 */
export function castFactLabel(fact: StackPaidFactView): string | null {
  switch (fact.type) {
    case "XValue":
      return `X=${fact.data.value}`;
    case "Kicked":
      return fact.data.count > 1 ? `kicked ×${fact.data.count}` : "kicked";
    case "AdditionalCost":
    case "CastVariant":
      // The engine words these; an empty label means nothing worth saying.
      return fact.data.label || null;
    case "Convoked":
      return `convoked ${fact.data.count}`;
    case "ManaSpent":
    case "ColorsSpent":
    case "AdditionalCostPaid":
      return null;
  }
}

/** The announced facts of one stack entry, in reading order. */
export function announcedFacts(detail: StackEntryDisplay | undefined): string[] {
  const facts = (detail?.paid ?? [])
    .map(castFactLabel)
    .filter((label): label is string => label != null);
  return [...new Set(facts)];
}
