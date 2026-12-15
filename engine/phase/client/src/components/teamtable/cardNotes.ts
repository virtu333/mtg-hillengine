import type { AbilityBlockEntry, AbilityBlockKind, GameObject, ManaCost } from "../../adapter/types.ts";
import { renderDescription } from "../../utils/description.ts";
import { manaCostToShards } from "../../viewmodel/costLabel.ts";

/** "{4}{G}{G}", for a preview line drawn with RichLabel. */
export function costText(cost: ManaCost): string {
  if (cost.type !== "Cost") return "{0}";
  const shards = manaCostToShards(cost);
  return shards.length ? shards.map((s) => `{${s}}`).join("") : "{0}";
}

/**
 * The cost the engine would charge now, when it isn't the printed one
 * (Sapling Nursery with landfall reductions, Thalia's tax, Omniscience).
 * Display only: `spellCosts` is the engine's figure.
 */
export function changedCost(effective: ManaCost | undefined, printed: ManaCost): ManaCost | null {
  if (!effective) return null;
  if (effective.type !== printed.type) return effective;
  if (effective.type !== "Cost") return null;
  const key = (c: ManaCost) => manaCostToShards(c).slice().sort().join(",");
  return key(effective) === key(printed) ? null : effective;
}

export function costNote(effective: ManaCost, printed: ManaCost): string {
  return effective.type === "NoCost"
    ? "Costs nothing to cast right now."
    : `Costs ${costText(effective)} right now (printed ${costText(printed)}).`;
}

const REASON: Record<AbilityBlockKind, string> = {
  CantBeActivated: "Can't be activated",
  CantActivateDuring: "Can't be activated right now",
  Prohibited: "Can't be activated",
  CostNotPayableNow: "Can't pay its cost right now",
};

/**
 * Why an ability of this card can't be used, from the engine's prohibition
 * read-out (`blocked_abilities`, Clarion Conqueror) and the acting player's
 * cost check (`activationBlockReasons`). One line per ability.
 */
export function blockedNote(
  obj: GameObject,
  objects: Record<string, GameObject> | undefined,
  reasons: readonly AbilityBlockEntry[] | undefined,
): string[] {
  const entries = [...(obj.blocked_abilities ?? []), ...(reasons ?? [])];
  const seen = new Set<string>();
  const lines: string[] = [];
  for (const entry of entries) {
    const key = `${entry.ability_index}:${entry.type}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const raw = obj.abilities[entry.ability_index]?.description;
    const ability = raw ? renderDescription(raw, obj.name) : null;
    const sources = (entry.sources ?? [])
      .map((id) => objects?.[String(id)]?.name)
      .filter((name): name is string => !!name);
    const reason = sources.length && entry.type !== "CostNotPayableNow"
      ? `Stopped by ${sources.join(", ")}`
      : REASON[entry.type];
    lines.push(ability ? `${reason}: ${ability}` : `${reason}.`);
  }
  return lines;
}
