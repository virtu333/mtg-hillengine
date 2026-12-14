import { useMemo } from "react";

import type { GameObject, ObjectId, PlayerId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { getWaitingForObjectChoiceIds, getWaitingForPlayerChoiceIds } from "../../viewmodel/gameStateView.ts";
import { ManaPoolSummary } from "../hud/ManaPoolSummary.tsx";
import { descriptionOf } from "../zone/CommandZone.tsx";
import { CardFace } from "./CardFace.tsx";
import { clickObject } from "./objectClick.ts";
import { useTableStore } from "./tableStore.ts";
import { useStackHighlights } from "./stackHighlights.ts";

export type ZoneName = "graveyard" | "exile" | "library";

interface PlateProps {
  playerId: PlayerId;
  name: string;
  sub: string;
  top: number;
  near: boolean;
  hasPriority: boolean;
}

/** Life total, name and one line under it. The life circle is the player's target. */
export function Plate({ playerId, name, sub, top, near, hasPriority }: PlateProps) {
  const life = useGameStore((s) => s.gameState?.players[playerId]?.life);
  const poison = useGameStore((s) => s.gameState?.players[playerId]?.poison_counters ?? 0);
  const energy = useGameStore((s) => s.gameState?.players[playerId]?.energy ?? 0);
  const playerCounters = useGameStore((s) => s.gameState?.players[playerId]?.player_counters);
  // Poison, energy and any other counters a player has, as "3 poison · 5 energy".
  const counters = [
    ...(poison > 0 ? [`${poison} poison`] : []),
    ...(energy > 0 ? [`${energy} energy`] : []),
    ...Object.entries(playerCounters ?? {})
      .filter(([kind, n]) => n > 0 && kind !== "poison" && kind !== "energy")
      .map(([kind, n]) => `${n} ${kind.toLowerCase()}`),
  ];
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  const targetable = canAct && getWaitingForPlayerChoiceIds(waitingFor).includes(playerId);
  const targeted = useStackHighlights().players.get(playerId);
  const ring = targetable || targeted ? "tt-tgt" : hasPriority ? "tt-ring" : "";
  return (
    <div className="tt-plate" style={{ top }}>
      <button
        type="button"
        className={`tt-life ${ring}`}
        data-motion-anchor={`life:${playerId}`}
        style={{ background: near ? "#1e2c4a" : "#3a2a1c", cursor: targetable ? "pointer" : "default" }}
        aria-label={targetable ? `Target ${name}` : `${name}: ${life} life`}
        onClick={() => {
          if (targetable) void dispatchAction({ type: "ChooseTarget", data: { target: { Player: playerId } } });
        }}
      >
        {life}
      </button>
      <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
        <span className="tt-name">{name}</span>
        <span className="tt-sub">
          {[sub, ...counters].filter(Boolean).join(" · ")}
        </span>
      </div>
      <PlayerMarks playerId={playerId} />
      {/* Floating mana, so a pool kept between spells or triggers stays in view. */}
      <ManaPoolSummary playerId={playerId} size="sm" />
    </div>
  );
}

const NO_OBJECTS: ObjectId[] = [];

/**
 * Things that sit on a player rather than on the battlefield rows: emblems
 * (CR 114) and Auras attached to the player (Curses). Small art tiles beside
 * the name; hover reads them, a click does what a click on a permanent does
 * (choose it as a target, activate it).
 */
function PlayerMarks({ playerId }: { playerId: PlayerId }) {
  const objects = useGameStore((s) => s.gameState?.objects);
  const command = useGameStore((s) => s.gameState?.command_zone ?? NO_OBJECTS);
  const auras = useGameStore((s) => s.gameState?.derived?.auras_attached_to_player?.[String(playerId)] ?? NO_OBJECTS);
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);

  const marks = useMemo(() => {
    if (!objects) return [];
    const emblems = command
      .map((id) => objects[id])
      .filter((o): o is GameObject => o?.is_emblem === true && o.controller === playerId)
      .map((obj) => ({ obj, label: "Emblem", text: descriptionOf(obj, "Emblem") }));
    const attached = auras
      .map((id) => objects[id])
      .filter((o): o is GameObject => o != null)
      .map((obj) => ({ obj, label: obj.name, text: null }));
    return [...emblems, ...attached];
  }, [objects, command, auras, playerId]);
  const choices = useMemo(
    () => new Set<ObjectId>(canAct ? getWaitingForObjectChoiceIds(waitingFor) : []),
    [canAct, waitingFor],
  );

  if (marks.length === 0) return null;
  return (
    <div className="tt-pmarks">
      {marks.map(({ obj, label, text }) => (
        <button
          key={obj.id}
          type="button"
          className={`tt-pmark${choices.has(obj.id) ? " tt-tgt" : ""}`}
          data-object-id={obj.id}
          aria-label={choices.has(obj.id) ? `Target ${label}` : label}
          onClick={() => clickObject(obj.id)}
          onMouseEnter={() => peek(obj.id, text ? [`Emblem${obj.emblem_source?.name ? ` from ${obj.emblem_source.name}` : ""}: ${text}`] : [])}
          onMouseLeave={() => unpeek(obj.id)}
        >
          <CardFace obj={obj} size="small" />
          <span>{label}</span>
        </button>
      ))}
    </div>
  );
}

interface PilesProps {
  playerId: PlayerId;
  whose: string;
  top: number;
  onView: (zone: ZoneName, playerId: PlayerId, launcher: HTMLButtonElement) => void;
}

/** Library count, graveyard (top card), and exile once anything is there. */
export function Piles({ playerId, whose, top, onView }: PilesProps) {
  const library = useGameStore((s) => s.gameState?.players[playerId]?.library.length ?? 0);
  const graveyard = useGameStore((s) => s.gameState?.players[playerId]?.graveyard);
  const exile = useGameStore((s) => s.gameState?.exile);
  const objects = useGameStore((s) => s.gameState?.objects);
  const gy = graveyard ?? [];
  const ex = (exile ?? []).filter((id) => objects?.[id]?.owner === playerId);
  const gyTop = gy.length ? objects?.[gy[gy.length - 1]] : undefined;
  const exTop = ex.length ? objects?.[ex[ex.length - 1] as ObjectId] : undefined;
  return (
    <div className="tt-piles" style={{ top }}>
      <button
        type="button"
        className="tt-lib"
        data-motion-anchor={`library:${playerId}`}
        aria-label={`${whose} library, ${library} cards`}
        onClick={(e) => onView("library", playerId, e.currentTarget)}
      >
        {library}
      </button>
      <button
        type="button"
        className="tt-gy"
        data-motion-anchor={`graveyard:${playerId}`}
        aria-label={`${whose} graveyard, ${gy.length} cards`}
        onClick={(e) => onView("graveyard", playerId, e.currentTarget)}
      >
        {gyTop && <CardFace obj={gyTop} />}
        <span>{gy.length}</span>
      </button>
      {ex.length > 0 && (
        <button
          type="button"
          className="tt-gy tt-ex"
          data-motion-anchor={`exile:${playerId}`}
          aria-label={`${whose} exile, ${ex.length} cards`}
          onClick={(e) => onView("exile", playerId, e.currentTarget)}
        >
          {exTop && <CardFace obj={exTop} />}
          <span>
            <i>Exile</i>
            {ex.length}
          </span>
        </button>
      )}
    </div>
  );
}
