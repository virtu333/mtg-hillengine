import type { Comparator, GameObject, ObjectId, SetMeasure } from "../../../adapter/types.ts";
import { manaValueOfObject } from "./manaValue.ts";

// Display mirror of the engine's `ExileAggregate` threshold (CR 117.1 +
// CR 601.2b). The engine re-validates the chosen set on submission; this only
// shows the running figure and keeps Confirm off until it is met.

function compare(lhs: number, comparator: Comparator, rhs: number): boolean {
  switch (comparator) {
    case "GT":
      return lhs > rhs;
    case "LT":
      return lhs < rhs;
    case "GE":
      return lhs >= rhs;
    case "LE":
      return lhs <= rhs;
    case "EQ":
      return lhs === rhs;
    case "NE":
      return lhs !== rhs;
  }
}

function propertyOf(obj: GameObject, measure: Exclude<SetMeasure, "DistinctCardTypes">): number | null {
  const property = measure.PropertyAggregate.property;
  if (property === "Power") return obj.power ?? 0;
  if (property === "Toughness") return obj.toughness ?? 0;
  if (property === "ManaValue") return manaValueOfObject(obj);
  return null;
}

/** The set's measure, or null when the client can't mirror it. */
export function measureSelection(
  objects: Record<ObjectId, GameObject | undefined>,
  selected: readonly ObjectId[],
  measure: SetMeasure,
): number | null {
  const chosen = selected
    .map((id) => objects[id])
    .filter((obj): obj is GameObject => obj != null);
  if (measure === "DistinctCardTypes") {
    // CR 205.2a: count each card type once across the set.
    const types = new Set<string>();
    for (const obj of chosen) {
      for (const type of obj.card_types.core_types) types.add(type);
    }
    return types.size;
  }
  const values: number[] = [];
  for (const obj of chosen) {
    const value = propertyOf(obj, measure);
    if (value == null) return null;
    values.push(value);
  }
  switch (measure.PropertyAggregate.function) {
    case "Sum":
      return values.reduce((sum, v) => sum + v, 0);
    case "Max":
      return values.length ? Math.max(...values) : 0;
    case "Min":
      return values.length ? Math.min(...values) : 0;
  }
}

/** Whether the measured figure meets the cost; null when it can't be mirrored. */
export function selectionMeetsCost(
  figure: number | null,
  comparator: Comparator,
  value: number,
): boolean | null {
  if (figure == null) return null;
  return compare(figure, comparator, value);
}
