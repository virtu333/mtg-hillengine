import { useEffect, useState } from "react";

import type { GameEvent, GameObject, ObjectId, PlayerId } from "../../adapter/types.ts";
import { getPlayerDisplayName } from "../../stores/multiplayerStore.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { agreeWithYou } from "../../viewmodel/agreeWithYou.ts";
import { CardFace } from "./CardFace.tsx";
import { useTableStore } from "./tableStore.ts";

/** How long a reveal stays face up beside the event line. */
const SHOW_MS = 20_000;
const MAX_FACES = 4;

export interface Reveal {
  player: PlayerId;
  ids: ObjectId[];
  names: string[];
}

/**
 * The latest public reveal in this batch of events that isn't a library top
 * (those are drawn on the library pile and its prompt). Display only: the
 * engine decided what was revealed and to whom.
 */
export function latestReveal(events: readonly GameEvent[], objects: Record<string, GameObject> | undefined): Reveal | null {
  for (let i = events.length - 1; i >= 0; i--) {
    const event = events[i];
    if (event.type !== "CardsRevealed") continue;
    const ids = event.data.card_ids ?? [];
    if (ids.some((id) => objects?.[id]?.zone === "Library")) continue;
    if (event.data.card_names.length === 0) continue;
    return { player: event.data.player, ids, names: event.data.card_names };
  }
  return null;
}

/**
 * A revealed card shown face up for a moment, the way it would be held up
 * across the table: a searched card "revealed" on the way to hand, a beheld
 * Elf, a wished-for card, an explore or cascade miss. The log keeps the line.
 */
export function RevealReceipt({ viewer, top }: { viewer: PlayerId; top: number }) {
  const events = useGameStore((s) => s.events);
  const objects = useGameStore((s) => s.gameState?.objects);
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  const turn = useGameStore((s) => s.gameState?.turn_number);
  const session = useGameStore((s) => s.gameSessionGeneration);
  const [reveal, setReveal] = useState<Reveal | null>(null);

  // A reveal belongs to the turn and game it happened in. Runs before the events effect so a reveal on the new turn still shows.
  useEffect(() => setReveal(null), [turn, session]);

  // A board where the revealed cards are back in the library (an undo or a
  // takeback put back the search that found them) no longer holds the reveal.
  // Checked on every board, not on the rewind notice: a takeback's restored
  // board can land after the reveal's own late-committed batch.
  useEffect(() => {
    // A reveal of cards that went back to hidden library spots comes with names and no ids:
    // nothing on the board says it was undone, so it stays its time.
    if (reveal && reveal.ids.length > 0 && reveal.ids.every((id) => objects?.[id] == null || objects[id].zone === "Library")) setReveal(null);
  }, [reveal, objects]);

  useEffect(() => {
    const next = latestReveal(events, useGameStore.getState().gameState?.objects);
    if (next) setReveal(next);
  }, [events]);

  useEffect(() => {
    if (!reveal) return;
    const timer = window.setTimeout(() => setReveal(null), SHOW_MS);
    return () => window.clearTimeout(timer);
  }, [reveal]);

  if (!reveal) return null;
  const who = getPlayerDisplayName(reveal.player, viewer);
  const verb = reveal.player === viewer ? agreeWithYou("reveals") : "reveals";
  const faces = reveal.ids
    .map((id) => objects?.[id])
    .filter((o): o is GameObject => o != null && o.name !== "" && !o.face_down)
    .slice(0, MAX_FACES);
  return (
    <div className="tt-reveal" style={{ top }} aria-label={`${who} ${verb} ${reveal.names.join(", ")}`}>
      <div className="tt-reveal-line">
        {who} {verb} {reveal.names.join(", ")}
      </div>
      {faces.length > 0 && (
        <div className="tt-reveal-cards">
          {faces.map((obj) => (
            <div
              key={obj.id}
              className="tt-reveal-card"
              onMouseEnter={() => peek(obj.id, [])}
              onMouseLeave={() => unpeek(obj.id)}
            >
              <CardFace obj={obj} />
            </div>
          ))}
        </div>
      )}
      <button type="button" className="tt-link" onClick={() => setReveal(null)}>
        Hide
      </button>
    </div>
  );
}
