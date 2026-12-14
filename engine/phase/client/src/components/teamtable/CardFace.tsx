import { memo } from "react";

import type { GameObject } from "../../adapter/types.ts";
import { useObjectBack } from "../../hooks/useObjectBack.ts";
import { cardImageLookup, tokenFiltersForObject } from "../../services/cardImageLookup.ts";
import { CardImage } from "../card/CardImage.tsx";
import { shouldRenderCardBack } from "../../viewmodel/cardProps.ts";

/**
 * The printed face of an object, filling its box. Image lookup (DFC faces,
 * tokens, face-down markers, owner printings) is Phase's, unchanged.
 */
export const CardFace = memo(function CardFace({
  obj,
  size = "small",
}: {
  obj: GameObject;
  size?: "small" | "normal" | "large";
}) {
  const sleeve = useObjectBack(obj.id);
  const { name, faceIndex, oracleId, faceName, ownerPrinting } = cardImageLookup(obj);
  const token = obj.display_source === "Token";
  return (
    <div className="tt-face">
      <CardImage
        cardName={name}
        faceIndex={faceIndex}
        oracleId={oracleId}
        faceName={faceName}
        ownerPrinting={ownerPrinting}
        size={size}
        isToken={token}
        tokenFilters={token ? tokenFiltersForObject(obj) : undefined}
        tokenImageRef={obj.token_image_ref}
        oracleText={token ? obj.token_rules_text : undefined}
        sleeve={sleeve}
        faceDown={shouldRenderCardBack(obj)}
        faceDownCause={obj.face_down ? obj.face_down_cause : undefined}
        foilHidden
      />
    </div>
  );
});
