import { useGameStore } from "../../stores/gameStore.ts";
import { CardFace } from "./CardFace.tsx";
import { useTableStore } from "./tableStore.ts";
import { RichLabel } from "../mana/RichLabel.tsx";

/** The hovered card, large, on the left, with what the face doesn't say under it. */
export function Peek({ top }: { top: number }) {
  const peekId = useTableStore((s) => s.peekId);
  const note = useTableStore((s) => s.peekNote);
  const obj = useGameStore((s) => (peekId != null ? s.gameState?.objects[peekId] : undefined));
  if (!obj) return null;
  const lines = note.filter(Boolean);
  return (
    <>
      <div className="tt-peek" style={{ top }}>
        <CardFace obj={obj} size="large" />
      </div>
      {lines.length > 0 && (
        <div className="tt-note" style={{ top: top + 357 }}>
          {lines.map((line) => (
            <RichLabel key={line} text={line} size="xs" />
          ))}
        </div>
      )}
    </>
  );
}
