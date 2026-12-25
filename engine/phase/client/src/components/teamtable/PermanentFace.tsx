import { memo, useMemo } from "react";

import type { GameObject, Keyword } from "../../adapter/types.ts";
import { useCardImage } from "../../hooks/useCardImage.ts";
import { cardImageLookup, tokenFiltersForObject } from "../../services/cardImageLookup.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { publicName, shouldRenderCardBack } from "../../viewmodel/cardProps.ts";
import { getKeywordIconClass, getKeywordName, isGrantedKeyword, sortKeywords } from "../../viewmodel/keywordProps.ts";
import { getCardDisplayColors } from "../card/cardFrame.ts";
import { CardFace } from "./CardFace.tsx";

/** Frame and name plate per color: the printed frame's hue and a pale tint of it. */
const FRAME: Record<string, { frame: string; plate: string }> = {
  White: { frame: "#d9cfae", plate: "#f3eedd" },
  Blue: { frame: "#2b77b0", plate: "#cfe0ec" },
  Black: { frame: "#4a4449", plate: "#cdc6c6" },
  Red: { frame: "#c04a33", plate: "#f0d2c5" },
  Green: { frame: "#34794f", plate: "#cfe0cf" },
};
const COLORLESS = { frame: "#8b979d", plate: "#d9dfe1" };
const GOLD = { frame: "#bf9a45", plate: "#f0e2b8" };
const LAND_PLATE = "#ddd8cf";

export function frameOf(obj: GameObject): { frame: string; plate: string } {
  const land = obj.card_types.core_types.includes("Land");
  const looks = getCardDisplayColors(obj.color, land, obj.card_types.subtypes, obj.available_mana_pips).map((c) => FRAME[c] ?? COLORLESS);
  if (looks.length === 0) return COLORLESS;
  if (looks.length === 1) return looks[0];
  if (looks.length > 2) return GOLD;
  return {
    frame: `linear-gradient(100deg, ${looks[0].frame} 38%, ${looks[1].frame} 62%)`,
    plate: land ? LAND_PLATE : GOLD.plate,
  };
}

/** A legend goes by its short name where the whole one would be too small to read. */
const LONG_NAME = 17;
export function plateName(obj: GameObject): string {
  const name = publicName(obj);
  return name.length > LONG_NAME && obj.card_types.supertypes.includes("Legendary") ? name.split(", ")[0] : name;
}

const NO_BADGES: Keyword[] = [];
const MAX_ICONS = 3;

/**
 * A permanent drawn as a small, whole card of its own: a closed frame in its
 * colors, its name, all of its art, and a foot with the keywords printed on it
 * and room for its P/T. Its rules text is one hover away. Keywords it gained
 * are the coins on its edge (cardStates.ts), so they aren't repeated here.
 */
export const PermanentFace = memo(function PermanentFace({ obj }: { obj: GameObject }) {
  const back = shouldRenderCardBack(obj);
  const token = obj.display_source === "Token";
  const { name, faceIndex, oracleId, faceName, ownerPrinting } = cardImageLookup(obj);
  const { src, advanceFailedSource } = useCardImage(back ? "" : name, {
    // Tokens have no art crop of their own: the whole image, cropped here.
    size: token ? "normal" : "art_crop",
    faceIndex,
    oracleId,
    faceName,
    ownerPrinting,
    isToken: token,
    tokenFilters: token ? tokenFiltersForObject(obj) : undefined,
    tokenImageRef: token ? obj.token_image_ref : undefined,
  });
  const badges = useGameStore((s) => s.gameState?.derived?.battlefield_keyword_badges?.[String(obj.id)] ?? NO_BADGES);
  const icons = useMemo(() => {
    const printed = sortKeywords([...badges]).filter((kw) => !isGrantedKeyword(kw, [...(obj.base_keywords ?? [])]) && getKeywordName(kw) !== "Ward");
    return [...new Set(printed.map(getKeywordIconClass).filter((icon) => icon != null))].slice(0, MAX_ICONS);
  }, [badges, obj.base_keywords]);

  if (back) return <CardFace obj={obj} size="normal" />;
  const { frame, plate } = frameOf(obj);
  const label = plateName(obj);
  const foot = obj.power != null || obj.loyalty != null || icons.length > 0;
  return (
    <div className="tt-face">
      <div
        className={foot ? "tt-perm tt-perm-footed" : "tt-perm"}
        style={{ ["--frame" as string]: frame, ["--plate" as string]: plate, ["--len" as string]: label.length }}
      >
        <div className="tt-perm-name"><span>{label}</span></div>
        <div className={token ? "tt-perm-art tt-perm-token" : "tt-perm-art"}>
          {src && <img src={src} alt="" draggable={false} onError={() => advanceFailedSource?.(src)} />}
        </div>
        {foot && <div className="tt-perm-foot">{icons.map((icon) => <i key={icon} className={`ms ${icon}`} />)}</div>}
      </div>
    </div>
  );
});
