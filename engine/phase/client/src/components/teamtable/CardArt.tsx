import { memo } from "react";

import type { GameObject, StackEntryDisplay } from "../../adapter/types.ts";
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

/** The picture of a source that is gone (a Food that paid with itself), from what the stack entry still says of it. */
const SpentArt = memo(function SpentArt({ detail, className = "" }: { detail: StackEntryDisplay; className?: string }) {
  const token = detail.token_image_ref != null;
  const { src, advanceFailedSource } = useCardImage(detail.source_name, {
    size: token ? "normal" : "art_crop",
    isToken: token,
    tokenImageRef: detail.token_image_ref,
    ownerPrinting: detail.printed_ref ? detail.printing : undefined,
    ownerPrintedRef: detail.printed_ref ?? undefined,
  });
  return (
    <span className={["tt-art", token ? "tt-art-token" : "", className].filter(Boolean).join(" ")}>
      {src && <img src={src} alt="" draggable={false} onError={() => advanceFailedSource?.(src)} />}
    </span>
  );
});

/** The picture of a spell or ability on the stack: its card while that exists, else what the entry remembers. */
export function EntryArt({ obj, detail, className }: { obj?: GameObject; detail?: StackEntryDisplay; className?: string }) {
  if (obj) return <CardArt obj={obj} className={className} />;
  return detail?.source_name ? <SpentArt detail={detail} className={className} /> : null;
}
