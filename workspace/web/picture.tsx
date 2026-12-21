import type { CSSProperties, ReactNode } from 'react';

/** The picture alone, cut from the card: Scryfall keeps one for every card image it serves. */
export const artUrl = (image?: string) => image?.replace('/small/', '/art_crop/');

/** A card's art behind whatever is on it. Without one, the plain cloth shows. */
export function Art({ image, className = '', style, children }: { image?: string; className?: string; style?: CSSProperties; children?: ReactNode }) {
  const url = artUrl(image);
  return (
    <div className={`art ${className}`} style={style}>
      {url && <img src={url} alt="" loading="lazy" onError={(e) => { e.currentTarget.style.visibility = 'hidden'; }} />}
      {children}
    </div>
  );
}
