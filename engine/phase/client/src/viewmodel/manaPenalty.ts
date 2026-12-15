import type { TFunction } from "i18next";

import type { ManaSourcePenalty } from "../adapter/types.ts";

/**
 * The life a mana source costs or the damage it deals to you (Starting Town,
 * Fiery Islet, painlands), from the engine's `penalty` read-out. Display only;
 * null when the source has no such cost.
 */
export function manaPenaltyText(t: TFunction<"game">, penalty: ManaSourcePenalty): string | null {
  if (typeof penalty !== "object") return null;
  if ("PaysLifeOnActivation" in penalty) {
    const amount = penalty.PaysLifeOnActivation.fixed_amount;
    return amount != null
      ? t("manaSourceSelection.paysLife", { count: amount })
      : t("manaSourceSelection.paysLifeVariable");
  }
  const amount = penalty.DealsDamageOnResolution.fixed_amount;
  return amount != null
    ? t("manaSourceSelection.dealsDamage", { count: amount })
    : t("manaSourceSelection.dealsDamageVariable");
}
