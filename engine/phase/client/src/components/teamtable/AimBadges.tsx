import type { GameObject } from "../../adapter/types.ts";
import { publicName } from "../../viewmodel/cardProps.ts";
import { CardArt } from "./CardArt.tsx";

/** More than this and the row of pictures would hide what it sits on. */
const MOST = 3;

/** What on the stack points at this card or player: one small round picture each. */
export function AimBadges({ by }: { by?: readonly GameObject[] }) {
  if (!by || by.length === 0) return null;
  const names = by.map(publicName).join(", ");
  return (
    <span className="tt-aims" role="img" aria-label={`Targeted by ${names}`} title={names}>
      {by.slice(0, MOST).map((obj) => <CardArt key={obj.id} obj={obj} className="tt-aim" />)}
      {by.length > MOST && <b>+{by.length - MOST}</b>}
    </span>
  );
}
