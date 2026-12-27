import { memo } from "react";

import { useCardImage } from "../../hooks/useCardImage.ts";

/** The picture of a card known only by its name (a decklist's). */
export const NamedArt = memo(function NamedArt({ name, className = "" }: { name: string; className?: string }) {
  const { src, advanceFailedSource } = useCardImage(name, { size: "art_crop" });
  return (
    <span className={`tt-art ${className}`}>
      {src && <img src={src} alt="" draggable={false} onError={() => advanceFailedSource?.(src)} />}
    </span>
  );
});
