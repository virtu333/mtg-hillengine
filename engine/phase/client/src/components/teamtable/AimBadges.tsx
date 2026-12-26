import { publicName } from "../../viewmodel/cardProps.ts";
import { EntryArt } from "./CardArt.tsx";
import type { Aim } from "./stackHighlights.ts";

/** More than this and the row of pictures would hide what it sits on. */
const MOST = 3;

/** What on the stack points at this card or player: one small round picture each. */
export function AimBadges({ by }: { by?: readonly Aim[] }) {
  if (!by || by.length === 0) return null;
  const names = by.map(({ obj, detail }) => (obj ? publicName(obj) : detail?.source_name)).join(", ");
  return (
    <span className="tt-aims" role="img" aria-label={`Targeted by ${names}`} title={names}>
      {by.slice(0, MOST).map(({ id, obj, detail }) => <EntryArt key={id} obj={obj} detail={detail} className="tt-aim" />)}
      {by.length > MOST && <b>+{by.length - MOST}</b>}
    </span>
  );
}
