import { memo } from "react";

import type { GameObject } from "../../adapter/types.ts";
import { useCardImage } from "../../hooks/useCardImage.ts";
import { cardImageLookup, tokenFiltersForObject } from "../../services/cardImageLookup.ts";
import { shouldRenderCardBack } from "../../viewmodel/cardProps.ts";

/**
 * Only the picture of a card, filling its box: a permanent's frame, a row of
 * the stack, the badge on a target. A hidden card shows its back instead.
 */
export const CardArt = memo(function CardArt({ obj, className = "" }: { obj: GameObject; className?: string }) {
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
  const classes = ["tt-art", token && !back ? "tt-art-token" : "", back ? "tt-art-back" : "", className].filter(Boolean).join(" ");
  return (
    <span className={classes}>
      {!back && src && <img src={src} alt="" draggable={false} onError={() => advanceFailedSource?.(src)} />}
    </span>
  );
});

/** The picture of a card known only by its name (a decklist's). */
export const NamedArt = memo(function NamedArt({ name, className = "" }: { name: string; className?: string }) {
  const { src, advanceFailedSource } = useCardImage(name, { size: "art_crop" });
  return (
    <span className={`tt-art ${className}`}>
      {src && <img src={src} alt="" draggable={false} onError={() => advanceFailedSource?.(src)} />}
    </span>
  );
});
