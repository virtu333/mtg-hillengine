import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import type { GameObject, ObjectId, SerializedPlayerIdKey } from "../../adapter/types.ts";
import { tableOwnsPrompt } from "../../config/teamTable.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { getOpponentDisplayName } from "../../stores/multiplayerStore.ts";
import { searchChoiceAllowsPartialFind, searchChoiceSubtitle } from "../modal/cardChoice/shared.tsx";
import { usePromptClickGuard } from "./promptClick.ts";
import { PromptPeekBar, SeeTableButton, resolvingSourceName, usePromptPeek } from "./PromptPeek.tsx";
import { TableCard } from "./TableCard.tsx";

const POSITION = ["Top", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh"];

interface Group {
  name: string;
  ids: ObjectId[];
  first: GameObject;
}

function groupByName(ids: readonly ObjectId[], objects: Record<string, GameObject | undefined>): Group[] {
  const groups = new Map<string, Group>();
  for (const id of ids) {
    const obj = objects[id];
    if (!obj) continue;
    const g = groups.get(obj.name);
    if (g) g.ids.push(id);
    else groups.set(obj.name, { name: obj.name, ids: [id], first: obj });
  }
  return [...groups.values()];
}

/**
 * A plain library search, in the middle of the table: the cards you can take,
 * copies stacked as ×N, gold ring on what you picked. "Whole library" shows
 * the rest of what you looked at, dimmed. The engine checks the pick
 * (`SelectCards`). You pick by clicking a card, so the gold button is Done,
 * greyed until a card is picked; a search that may find nothing offers "Find
 * nothing" beside it as a quiet button, so a stray click on the gold button
 * never fails to find. When nothing matches, the gold button is Find nothing.
 */
export function SearchPrompt() {
  const { t } = useTranslation("game");
  const waitingFor = useGameStore((s) => s.waitingFor);
  const objects = useGameStore((s) => s.gameState?.objects);
  const searches = useGameStore((s) => s.gameState?.active_library_searches);
  const canAct = useCanActForWaitingState();

  const prompt = canAct && waitingFor?.type === "SearchChoice" && tableOwnsPrompt(waitingFor) ? waitingFor : null;
  const key = prompt ? `${prompt.data.count}:${prompt.data.cards.join(",")}` : "";
  // eslint-disable-next-line react-hooks/exhaustive-deps -- the prompt's identity is its count and cards
  const cards = useMemo(() => prompt?.data.cards ?? [], [key]);

  const sourceName = useGameStore((s) => resolvingSourceName(s.gameState));
  const [peeking, setPeeking] = usePromptPeek(key);
  const [picked, setPicked] = useState<ObjectId[]>([]);
  const [showAll, setShowAll] = useState(false);
  const [sent, setSent] = useState(false);
  const fresh = usePromptClickGuard();
  useEffect(() => {
    setPicked([]);
    setShowAll(false);
    setSent(false);
  }, [cards]);

  if (!prompt || !objects) return null;
  const data = prompt.data;

  const choosable = new Set(cards);
  const lookedAt = searches?.[String(data.player) as SerializedPlayerIdKey]?.looked_at ?? [];
  const rest = [...new Set(lookedAt.map(([, , identity]) => identity.object_id))].filter((id) => !choosable.has(id));
  const groups = groupByName(cards, objects);
  const restGroups = showAll ? groupByName(rest, objects) : [];

  const partial = searchChoiceAllowsPartialFind(data);
  const valid = partial ? picked.length <= data.count : picked.length === data.count;
  const ordered = data.ordering_hint === "OrderedToLibraryTop";
  // Nothing to pick: finding nothing is the only answer, so it is the main button.
  const onlyNothing = groups.length === 0;
  const canDone = onlyNothing || (valid && picked.length > 0);
  const offerNothing = partial && picked.length === 0 && !onlyNothing;
  const findNothing = (event: React.MouseEvent) => {
    if (sent || !fresh(event)) return;
    setSent(true);
    void dispatchAction({ type: "SelectCards", data: { cards: [] } }).finally(() => setSent(false));
  };

  const clickGroup = (g: Group) => {
    const mine = picked.filter((id) => g.ids.includes(id));
    if (data.count === 1) {
      setPicked(mine.length > 0 ? [] : [g.ids[0]]);
      return;
    }
    const free = g.ids.find((id) => !picked.includes(id));
    if (picked.length < data.count && free != null) setPicked([...picked, free]);
    else setPicked(picked.filter((id) => !g.ids.includes(id)));
  };

  const done = (event: React.MouseEvent) => {
    if (sent || !canDone || !fresh(event)) return;
    setSent(true);
    void dispatchAction({ type: "SelectCards", data: { cards: picked } }).finally(() => setSent(false));
  };

  const chipFor = (g: Group): string | null => {
    const mine = picked.filter((id) => g.ids.includes(id));
    if (mine.length === 0) return null;
    if (data.count === 1) return "Picked";
    if (ordered) return mine.map((id) => POSITION[picked.indexOf(id)] ?? `${picked.indexOf(id) + 1}th`).join(", ");
    return mine.length > 1 ? `${mine.length} picked` : "Picked";
  };

  // Few choices show large; a whole library shows small.
  const size = groups.length + restGroups.length > 6 ? "md" : "lg";
  // CR 701.23a: whose library is searched is the engine's; an opponent's
  // library (Bribery, Praetor's Grasp) is named as theirs.
  const owner = data.library_owner ?? data.player;
  const whose = owner === data.player ? "your" : `${getOpponentDisplayName(owner)}'s`;
  const title = sourceName ? `${sourceName}: search ${whose} library` : `Search ${whose} library`;

  if (peeking) return <PromptPeekBar title={title} onBack={() => setPeeking(false)} />;

  return (
    <div className="tt-scrim" role="dialog" aria-label={title}>
      <div className="tt-dig">
        <span className="tt-dig-title">{title}</span>
        <SeeTableButton onClick={() => setPeeking(true)} />
        <span className="tt-dig-sub">{searchChoiceSubtitle(data, t)}</span>
        <div className="tt-find">
          {groups.length === 0 && <span className="tt-dig-sub">{`Nothing in ${whose} library matches.`}</span>}
          {groups.map((g) => {
            const isPicked = picked.some((id) => g.ids.includes(id));
            return (
              <div key={g.name} className="tt-dig-card">
                <TableCard
                  obj={g.first}
                  size={size}
                  faceSize="normal"
                  bare
                  count={g.ids.length}
                  // Each click of a double-click takes another copy when the search asks for more than one.
                  repeatable={data.count > 1 && g.ids.length > 1}
                  marks={[isPicked ? "pick" : "tgt"]}
                  onClick={() => clickGroup(g)}
                />
                <span className="tt-dig-pos">{chipFor(g) ?? ""}</span>
              </div>
            );
          })}
          {restGroups.map((g) => (
            <div key={`rest:${g.name}`} className="tt-dig-card">
              <TableCard obj={g.first} size={size} faceSize="normal" bare count={g.ids.length} marks={["dim"]} />
              <span className="tt-dig-pos" />
            </div>
          ))}
        </div>
        <div style={{ display: "flex", gap: 12, alignItems: "center" }}>
          {rest.length > 0 && (
            <button type="button" className="tt-btn tt-quiet" onClick={() => setShowAll(!showAll)}>
              {showAll ? "Only cards you can take" : `Whole library (${rest.length + cards.length})`}
            </button>
          )}
          {offerNothing && (
            <button type="button" className="tt-btn tt-quiet" onClick={findNothing} disabled={sent}>
              Find nothing
            </button>
          )}
          <button type="button" className={`tt-btn ${canDone ? "tt-go" : "tt-idle"}`} onClick={done} disabled={sent || !canDone}>
            {onlyNothing ? "Find nothing" : "Done"}
          </button>
        </div>
      </div>
    </div>
  );
}
