import type { ObjectId, PlayerId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { getWaitingForPlayerChoiceIds } from "../../viewmodel/gameStateView.ts";
import { ManaPoolSummary } from "../hud/ManaPoolSummary.tsx";
import { CardFace } from "./CardFace.tsx";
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
      {/* Floating mana, so a pool kept between spells or triggers stays in view. */}
      <ManaPoolSummary playerId={playerId} size="sm" />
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
