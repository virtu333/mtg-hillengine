import { memo } from "react";
import type { GameObject } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useCardImage } from "../../../hooks/useCardImage.ts";
import { cardImageLookup, tokenFiltersForObject } from "../../../services/cardImageLookup.ts";
import { getCardDisplayColors } from "../../card/cardFrame.ts";
import { shouldRenderCardBack } from "../../../viewmodel/cardProps.ts";
import { getKeywordIconClass, getKeywordDisplayText, isGrantedKeyword, sortKeywords } from "../../../viewmodel/keywordProps.ts";
import { CardFace } from "../CardFace.tsx";

/** Frame and plate per color: the frame is the printed one's hue, the plate its pale tint. */
const FRAME: Record<string, [string, string]> = {
  White: ["#d9cfae", "#f3eedd"], Blue: ["#2b77b0", "#cfe0ec"], Black: ["#4a4449", "#cdc6c6"],
  Red: ["#c04a33", "#f0d2c5"], Green: ["#34794f", "#cfe0cf"], Colorless: ["#8b979d", "#d9dfe1"],
};
const GOLD: [string, string] = ["#bf9a45", "#f0e2b8"];

/** A permanent drawn as a small, whole card: frame, name, all of the art, and a foot for its numbers. */
export const TileFace = memo(function TileFace({ obj }: { obj: GameObject }) {
  const look = cardImageLookup(obj);
  const token = obj.display_source === "Token";
  const back = shouldRenderCardBack(obj);
  const { src, advanceFailedSource } = useCardImage(back ? "" : look.name, {
    size: token ? "normal" : "art_crop", faceIndex: look.faceIndex, isToken: token,
    tokenFilters: token ? tokenFiltersForObject(obj) : undefined, tokenImageRef: token ? obj.token_image_ref : undefined,
    oracleId: look.oracleId, faceName: look.faceName, ownerPrinting: look.ownerPrinting,
  });
  const badges = useGameStore((s) => s.gameState?.derived?.battlefield_keyword_badges?.[String(obj.id)]);
  if (back) return <CardFace obj={obj} size="normal" />;
  const land = obj.card_types.core_types.includes("Land");
  const cols = getCardDisplayColors(obj.color, land, obj.card_types.subtypes, obj.available_mana_pips);
  const f = cols.map((c) => FRAME[c] ?? FRAME.Colorless);
  const [frame, plate] = f.length === 0 ? FRAME.Colorless : f.length === 1 ? f[0]
    : f.length === 2 ? [`linear-gradient(100deg, ${f[0][0]} 38%, ${f[1][0]} 62%)`, land ? "#ddd8cf" : GOLD[1]] : GOLD;
  const words = sortKeywords([...(badges ?? [])]).filter((k) => !isGrantedKeyword(k, [...(obj.base_keywords ?? [])]) && !getKeywordDisplayText(k).startsWith("Ward"));
  // A name that doesn't fit gets smaller, and a legend goes by its short name.
  const short = obj.name.length > 17 ? obj.name.split(/, | \/\/ /)[0] : obj.name;
  const foot = obj.power != null || obj.loyalty != null || words.length > 0;
  return (
    <div className="tt-face tt-tile">
      <div className="tl" style={{ ["--fr" as string]: frame, ["--pl" as string]: plate }} data-token={token || undefined} data-foot={foot || undefined}>
        <div className="tl-n" style={{ ["--len" as string]: short.length }}><span>{short}</span></div>
        <div className="tl-a">{src && <img src={src} alt="" draggable={false} onError={() => advanceFailedSource?.(src)} className={token ? "tl-tok" : ""} />}</div>
        {foot && <div className="tl-f">{words.slice(0, 3).map((k) => { const i = getKeywordIconClass(k); return i ? <i key={i} className={`ms ${i}`} title={getKeywordDisplayText(k)} /> : null; })}</div>}
      </div>
    </div>
  );
});

