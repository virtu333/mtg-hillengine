import { useEffect, useMemo, useState } from "react";

import type { GameObject, ObjectId } from "../../adapter/types.ts";
import { tableOwnsPrompt } from "../../config/teamTable.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { PromptPeekBar, SeeTableButton, resolvingSourceName, usePromptPeek } from "./PromptPeek.tsx";
import { TableCard } from "./TableCard.tsx";

const POSITION = ["Top", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh"];

/**
 * Scry and surveil, in the middle of the table: the cards large, each with a
 * two-way switch (top of library, or bottom / graveyard), and Done. Cards you
 * keep go back in the order shown, left first on top; the arrows on a kept
 * card move it. The engine takes the kept cards in order (`SelectCards`) and
 * puts the rest where the effect says.
 */
export function LibraryPrompt() {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const objects = useGameStore((s) => s.gameState?.objects);
  const canAct = useCanActForWaitingState();

  const prompt =
    canAct && tableOwnsPrompt(waitingFor) && (waitingFor?.type === "ScryChoice" || waitingFor?.type === "SurveilChoice")
      ? waitingFor
      : null;
  const key = prompt ? `${prompt.type}:${prompt.data.cards.join(",")}` : "";
  // eslint-disable-next-line react-hooks/exhaustive-deps -- the prompt's identity is its type and cards
  const cards = useMemo(() => prompt?.data.cards ?? [], [key]);

  const sourceName = useGameStore((s) => resolvingSourceName(s.gameState));
  const [peeking, setPeeking] = usePromptPeek(key);
  const [order, setOrder] = useState<ObjectId[]>(cards);
  const [away, setAway] = useState<ReadonlySet<ObjectId>>(new Set());
  const [sent, setSent] = useState(false);
  // A new prompt starts fresh.
  useEffect(() => {
    setOrder(cards);
    setAway(new Set());
    setSent(false);
  }, [cards]);

  if (!prompt || !objects) return null;

  const surveil = prompt.type === "SurveilChoice";
  const awayLabel = surveil ? "Graveyard" : "Bottom";
  const keepLabel = surveil ? "Library" : "Top";
  const kept = order.filter((id) => !away.has(id));
  const verb = `${surveil ? "Surveil" : "Scry"} ${cards.length}`;
  const title = sourceName ? `${sourceName}: ${verb.toLowerCase()}` : verb;

  const toggle = (id: ObjectId, toAway: boolean) => {
    const next = new Set(away);
    if (toAway) next.add(id);
    else next.delete(id);
    setAway(next);
  };
  const move = (id: ObjectId, delta: -1 | 1) => {
    const keptIds = order.filter((c) => !away.has(c));
    const i = keptIds.indexOf(id);
    const j = i + delta;
    if (i < 0 || j < 0 || j >= keptIds.length) return;
    [keptIds[i], keptIds[j]] = [keptIds[j], keptIds[i]];
    setOrder([...keptIds, ...order.filter((c) => away.has(c))]);
  };
  const done = () => {
    if (sent) return;
    setSent(true);
    void dispatchAction({ type: "SelectCards", data: { cards: kept } }).finally(() => setSent(false));
  };

  const size = cards.length > 3 ? "lg" : "xl";

  if (peeking) return <PromptPeekBar title={title} onBack={() => setPeeking(false)} />;

  return (
    <div className="tt-scrim" role="dialog" aria-label={title}>
      <div className="tt-dig">
        <span className="tt-dig-title">{title}</span>
        <SeeTableButton onClick={() => setPeeking(true)} />
        <div className="tt-dig-cards">
          {order.map((id) => {
            const obj: GameObject | undefined = objects[id];
            if (!obj) return null;
            const isAway = away.has(id);
            const keptIndex = kept.indexOf(id);
            const label = isAway ? awayLabel : kept.length > 1 ? POSITION[keptIndex] ?? `${keptIndex + 1}th` : "Top";
            return (
              <div key={id} className="tt-dig-card">
                <span className="tt-dig-pos">{label}</span>
                <TableCard obj={obj} size={size} faceSize="large" bare marks={isAway ? ["dim"] : []} />
                <div className="tt-seg" role="group" aria-label={`${obj.name}: where it goes`}>
                  <button type="button" className={isAway ? "" : "on"} aria-pressed={!isAway} onClick={() => toggle(id, false)}>
                    {keepLabel}
                  </button>
                  <button type="button" className={isAway ? "on" : ""} aria-pressed={isAway} onClick={() => toggle(id, true)}>
                    {awayLabel}
                  </button>
                </div>
                {!isAway && kept.length > 1 && (
                  <div className="tt-dig-move">
                    <button type="button" aria-label={`Move ${obj.name} up`} disabled={keptIndex === 0} onClick={() => move(id, -1)}>
                      ←
                    </button>
                    <button type="button" aria-label={`Move ${obj.name} down`} disabled={keptIndex === kept.length - 1} onClick={() => move(id, 1)}>
                      →
                    </button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
        <button type="button" className="tt-btn tt-go" onClick={done} disabled={sent}>
          Done
        </button>
      </div>
    </div>
  );
}
