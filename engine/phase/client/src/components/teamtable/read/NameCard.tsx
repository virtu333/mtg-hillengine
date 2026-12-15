import { CardImage } from "../../card/CardImage.tsx";

/**
 * A card drawn by name, with no game object behind it: a row of the read
 * panel's list, or a guess about a card in their hand. It carries no owner
 * printing, as there is no owner card to take one from.
 */
export function NameCard({ name, size = "small" }: { name: string; size?: "small" | "normal" | "large" }) {
  return <CardImage cardName={name} size={size} />;
}
