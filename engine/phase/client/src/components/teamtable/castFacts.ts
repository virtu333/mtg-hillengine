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
      return additionalCostLabel(fact.data.origin, fact.data.count);
    case "CastVariant":
      return castVariantLabel(fact.data.variant);
    case "Convoked":
      return `convoked ${fact.data.count}`;
    case "ManaSpent":
    case "ColorsSpent":
    case "AdditionalCostPaid":
      return null;
  }
}

export function additionalCostLabel(origin: string, count: number): string | null {
  const times = count > 1 ? ` ×${count}` : "";
  switch (origin) {
    case "Bargain":
      return "bargained";
    case "Gift":
      return "gift promised";
    case "Replicate":
      return `replicated${times}`;
    case "Offspring":
      return "offspring paid";
    case "Casualty":
      return "casualty paid";
    case "Squad":
      return `squad${times}`;
    case "Conspire":
      return "conspired";
    case "Teamwork":
      return "teamwork paid";
    default:
      return null;
  }
}

/** The engine sends the variant's debug name; permission variants carry fields. */
export function castVariantLabel(variant: string): string {
  const name = variant.split(/[ ({]/)[0];
  switch (name) {
    case "Evoke":
      return "evoked";
    case "Warp":
      return "warped";
    case "Dash":
      return "dashed";
    case "Blitz":
      return "blitzed";
    case "Emerge":
      return "emerged";
    case "Escape":
      return "escaped";
    case "GraveyardPermission":
      return "from graveyard";
    case "HandPermission":
      return "from hand";
    case "ExilePermission":
      return "from exile";
    default:
      return `${name.toLowerCase()} cost`;
  }
}

/** The announced facts of one stack entry, in reading order. */
export function announcedFacts(detail: StackEntryDisplay | undefined): string[] {
  const facts = (detail?.paid ?? [])
    .map(castFactLabel)
    .filter((label): label is string => label != null);
  return [...new Set(facts)];
}
