import { useEffect, useState } from "react";

import type { ManaCost } from "../../../adapter/types.ts";
import { getCardFaceData } from "../../../services/engineRuntime.ts";
import { cardKey, type CardInfo } from "./readModel.ts";

/** What the read panel shows of a card it has no game object for. */
export interface PanelCardInfo extends CardInfo {
  cost: ManaCost | null;
}

interface FaceData {
  mana_cost?: ManaCost;
  card_type?: { core_types?: string[] };
}

const cache = new Map<string, PanelCardInfo | null>();
const pending = new Map<string, Promise<PanelCardInfo | null>>();

function lookup(name: string): Promise<PanelCardInfo | null> {
  const key = cardKey(name);
  const hit = cache.get(key);
  if (hit !== undefined) return Promise.resolve(hit);
  let promise = pending.get(key);
  if (!promise) {
    promise = getCardFaceData(name.split(" // ")[0].trim())
      .then((raw) => {
        const face = raw as FaceData | null;
        const info = face ? { types: face.card_type?.core_types ?? [], cost: face.mana_cost ?? null } : null;
        cache.set(key, info);
        return info;
      })
      .catch(() => {
        cache.set(key, null);
        return null;
      })
      .finally(() => pending.delete(key));
    pending.set(key, promise);
  }
  return promise;
}

/**
 * Card types and mana costs for a list of names, from the engine's card
 * database (the same lookup the deck builder uses). Names not found yet map
 * to nothing; the panel places them with the spells until they arrive.
 */
export function useCardInfo(names: readonly string[]): ReadonlyMap<string, PanelCardInfo> {
  const [version, setVersion] = useState(0);
  const joined = names.join("\n");
  useEffect(() => {
    let alive = true;
    const missing = joined.split("\n").filter((name) => name && !cache.has(cardKey(name)));
    if (missing.length === 0) return;
    void Promise.all(missing.map(lookup)).then(() => {
      if (alive) setVersion((v) => v + 1);
    });
    return () => {
      alive = false;
    };
  }, [joined]);
  const out = new Map<string, PanelCardInfo>();
  for (const name of names) {
    const info = cache.get(cardKey(name));
    if (info) out.set(cardKey(name), info);
  }
  void version;
  return out;
}
