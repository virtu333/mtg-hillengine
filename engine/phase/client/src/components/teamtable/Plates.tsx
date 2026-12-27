import { type ReactNode, useMemo } from "react";
import { useTranslation } from "react-i18next";

import type { GameObject, ManaType, ManaUnit, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useAssist } from "../../config/assist.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState, usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { getWaitingForObjectChoiceIds, getWaitingForPlayerChoiceIds } from "../../viewmodel/gameStateView.ts";
import { usePlayerDesignations } from "../../hooks/usePlayerDesignations.ts";
import { knownCardsToDraw, knownLibraryTop } from "../../viewmodel/knownCards.ts";
import { groupManaPoolUnits, manaGroupTooltip } from "../../viewmodel/manaPoolGroups.ts";
import { ManaSymbol } from "../mana/ManaSymbol.tsx";
import { descriptionOf } from "../zone/CommandZone.tsx";
import { CardFace } from "./CardFace.tsx";
import { aimAtPlayer, canAimAtPlayer } from "./attackAim.ts";
import { clickObject } from "./objectClick.ts";
import { usePayPrompt } from "./PayBar.tsx";
import { plateDelayedTriggers } from "./objectMarks.ts";
import { usePromptClickGuard } from "./promptClick.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { useTableStore } from "./tableStore.ts";
import { useStackHighlights, useTargetArt } from "./stackHighlights.ts";
import { AimBadges } from "./AimBadges.tsx";

export type ZoneName = "graveyard" | "exile" | "library";

interface PlateProps {
  playerId: PlayerId;
  name: string;
  sub: string;
  top: number;
  near: boolean;
  hasPriority: boolean;
  /** It is this player's turn: a dot before the name, in the turn's colour. */
  turn?: boolean;
  /** The far player's hand, beside the name. */
  hand?: ReactNode;
  /** The cards of that hand you can see, by name. */
  open?: ReactNode;
}

/** Life total, name and one line under it. The life circle is the player's target. */
export function Plate({ playerId, name, sub, top, near, hasPriority, turn = false, hand, open }: PlateProps) {
  const life = useGameStore((s) => s.gameState?.players[playerId]?.life);
  // The ring around the total is full at the starting life the engine reports.
  const startingLife = useGameStore((s) => s.gameState?.derived?.starting_life?.[String(playerId)] ?? s.gameState?.format_config?.starting_life ?? 20);
  const poison = useGameStore((s) => s.gameState?.players[playerId]?.poison_counters ?? 0);
  const energy = useGameStore((s) => s.gameState?.players[playerId]?.energy ?? 0);
  const playerCounters = useGameStore((s) => s.gameState?.players[playerId]?.player_counters);
  const speed = useGameStore((s) => s.gameState?.players[playerId]?.speed ?? 0);
  const { isMonarch, hasInitiative, hasCityBlessing } = usePlayerDesignations(playerId);
  // Poison, energy and any other counters a player has, as "3 poison · 5 energy",
  // then speed (CR 702.179) and the designations the player holds (monarch,
  // initiative, the city's blessing), all as the engine reports them.
  const counters = [
    ...(poison > 0 ? [`${poison} poison`] : []),
    ...(energy > 0 ? [`${energy} energy`] : []),
    ...Object.entries(playerCounters ?? {})
      .filter(([kind, n]) => n > 0 && kind !== "poison" && kind !== "energy")
      .map(([kind, n]) => `${n} ${kind.toLowerCase()}`),
    ...(speed > 0 ? [`speed ${speed}`] : []),
    ...(isMonarch ? ["monarch"] : []),
    ...(hasInitiative ? ["initiative"] : []),
    ...(hasCityBlessing ? ["city's blessing"] : []),
  ];
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  // While declaring attackers, a picked attacker can be sent at this player.
  const aiming = useTableStore((s) => s.aimingAttacker);
  const aimingAll = useTableStore((s) => s.aimingAll);
  const attackers = useUiStore((s) => s.selectedAttackers);
  const aimable = canAct && waitingFor?.type === "DeclareAttackers"
    && canAimAtPlayer(useGameStore.getState().gameState, aiming, playerId, aimingAll ? attackers : null);
  const targetable = (canAct && getWaitingForPlayerChoiceIds(waitingFor).includes(playerId)) || aimable;
  const targeted = useStackHighlights().players.get(playerId);
  const aimedBy = useTargetArt().players.get(playerId);
  const fresh = usePromptClickGuard();
  const ring = targetable || targeted ? "tt-tgt" : hasPriority ? "tt-ring" : "";
  return (
    <div className={near ? "tt-plate" : "tt-plate tt-plate-far"} style={{ top }}>
      <button
        type="button"
        className={`tt-life ${ring}`}
        data-motion-anchor={`life:${playerId}`}
        style={{ ["--life" as string]: Math.max(0, Math.min(1, (life ?? 0) / startingLife)), cursor: targetable ? "pointer" : "default" }}
        aria-label={targetable ? `Target ${name}` : `${name}: ${life} life`}
        onClick={(event) => {
          if (!fresh(event)) return;
          if (aimable) aimAtPlayer(playerId);
          else if (targetable) void dispatchAction({ type: "ChooseTarget", data: { target: { Player: playerId } } });
        }}
      >
        <span>{life}</span>
        <AimBadges by={aimedBy} />
      </button>
      <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
        <span className="tt-name">
          {turn && <i className="tt-turn-dot" data-turn={near ? "mine" : "theirs"} title={`${name}'s turn`} />}
          {name}
        </span>
        <span className="tt-sub">
          {[sub, ...(near ? counters : [])].filter(Boolean).join(" · ")}
        </span>
      </div>
      {hand}
      <div className="tt-plate-more">
        {open}
        {!near && counters.length > 0 && <span className="tt-sub tt-plate-counters">{counters.join(" · ")}</span>}
        <PlayerMarks playerId={playerId} />
        {/* Floating mana, so a pool kept between spells or triggers stays in view. */}
        <FloatingMana playerId={playerId} />
      </div>
    </div>
  );
}

const NO_OBJECTS: ObjectId[] = [];
const NO_MANA: ManaUnit[] = [];
const NO_PINS: number[] = [];

const SHARD: Record<ManaType, string> = { White: "W", Blue: "U", Black: "B", Red: "R", Green: "G", Colorless: "C" };

/**
 * Mana in the player's pool, as mana symbols with a count. Mana that can
 * only be spent on some things gets a dotted ring; hover says what on.
 *
 * While its owner pays by hand, the pool is how they choose which floating
 * mana pays (CR 118.3a): a click on a symbol moves one of that mana onto the
 * spell (Pay spends it first), shown with a gold ring; a click on a ringed
 * symbol takes one back. Mana left unchosen is spent as the engine sees fit.
 */
function FloatingMana({ playerId }: { playerId: PlayerId }) {
  const { t } = useTranslation("game");
  const units = useGameStore((s) => s.gameState?.players[playerId]?.mana_pool.mana ?? NO_MANA);
  const paying = usePayPrompt();
  const payer = useGameStore((s) => (s.waitingFor?.type === "ManaPayment" ? s.waitingFor.data.player : null));
  const pinned = useGameStore((s) => s.gameState?.pending_cast?.pinned_pool_units ?? NO_PINS);
  const groups = useMemo(() => groupManaPoolUnits(units), [units]);
  if (groups.length === 0) return null;
  const choosing = paying && payer === playerId;
  return (
    <div className="tt-pool" aria-label="Floating mana">
      {groups.map((g, i) => {
        const tip = manaGroupTooltip(t, g);
        if (!choosing) {
          return (
            <span key={i} className={g.special ? "tt-pool-g special" : "tt-pool-g"} title={tip}>
              <ManaSymbol shard={SHARD[g.color]} size="sm" />
              {g.pipIds.length > 1 && <b>{g.pipIds.length}</b>}
            </span>
          );
        }
        const chosen = g.pipIds.filter((id) => pinned.includes(id));
        const free = g.pipIds.filter((id) => !pinned.includes(id));
        const symbol = `{${SHARD[g.color]}}`;
        const name = g.snow ? `snow ${symbol}` : symbol;
        const cls = `tt-pool-g tt-pool-pick${g.special ? " special" : ""}`;
        // Spend always comes first and stays put (disabled once all of it is
        // chosen), so a second click on the same spot never takes a pick back.
        return (
          <span key={i} style={{ display: "inline-flex", gap: 4 }}>
            <button
              type="button"
              className={cls}
              title={tip}
              aria-label={`Spend ${name}`}
              disabled={free.length === 0}
              onClick={() => free.length > 0 && void dispatchAction({ type: "SpendPoolMana", data: { pip_id: free[0] } })}
            >
              <ManaSymbol shard={SHARD[g.color]} size="sm" />
              {free.length > 1 && <b>{free.length}</b>}
            </button>
            {chosen.length > 0 && (
              <button
                type="button"
                className={`${cls} on`}
                title={tip}
                aria-label={`Keep ${name}`}
                onClick={() => void dispatchAction({ type: "UnspendPoolMana", data: { pip_id: chosen[chosen.length - 1] } })}
              >
                <ManaSymbol shard={SHARD[g.color]} size="sm" />
                {chosen.length > 1 && <b>{chosen.length}</b>}
              </button>
            )}
          </span>
        );
      })}
    </div>
  );
}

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
  const gameState = useGameStore((s) => s.gameState);
  const waits = useMemo(() => plateDelayedTriggers(gameState, playerId), [gameState, playerId]);

  if (marks.length === 0 && waits.length === 0) return null;
  return (
    <div className="tt-pmarks">
      {/* CR 603.7: delayed triggers this player is waiting on, from cards no longer on the battlefield. */}
      {waits.map((wait, index) => (
        <span key={`wait-${index}`} className="tt-pwait" title={wait.text} aria-label={wait.text}>
          <b>{wait.source_name}</b>
          {wait.label}
        </span>
      ))}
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

/**
 * Library count, graveyard (top card), and exile once anything is there. A
 * library top you know (Mishra's Bauble, Courser of Kruphix) lies face up on
 * the library; a dashed gold edge means only you see it. A pile holding a card
 * you can choose right now (Ghost Vacuum's targets) is ringed.
 */
export function Piles({ playerId, whose, top, onView }: PilesProps) {
  const gameState = useGameStore((s) => s.gameState);
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  const library = gameState?.players[playerId]?.library.length ?? 0;
  const objects = gameState?.objects;
  const gy = gameState?.players[playerId]?.graveyard ?? NO_OBJECTS;
  const ex = useMemo(
    () => (gameState?.exile ?? NO_OBJECTS).filter((id) => objects?.[id]?.owner === playerId),
    [gameState?.exile, objects, playerId],
  );
  const { features } = useAssist();
  const viewer = usePlayerId();
  // A top only this viewer saw (Mishra's Bauble) stays on the pile when the
  // match keeps known cards; a top revealed to everyone always shows.
  const knownTop = useMemo(() => {
    const top = knownLibraryTop(gameState, playerId, viewer);
    return top && knownCardsToDraw([top], features.knownCards).length > 0 ? top : null;
  }, [gameState, playerId, viewer, features.knownCards]);
  const topObj = knownTop ? objects?.[knownTop.id] : undefined;
  const choices = useMemo(
    () => new Set<ObjectId>(canAct ? getWaitingForObjectChoiceIds(waitingFor) : []),
    [canAct, waitingFor],
  );
  const gyChoices = gy.filter((id) => choices.has(id)).length;
  const exChoices = ex.filter((id) => choices.has(id)).length;
  const gyTop = gy.length ? objects?.[gy[gy.length - 1]] : undefined;
  const exTop = ex.length ? objects?.[ex[ex.length - 1] as ObjectId] : undefined;
  const topNote = knownTop?.shared
    ? `Top of ${whose.toLowerCase()} library. Both players see it.`
    : `Top of ${whose.toLowerCase()} library. Only you see it.`;
  return (
    <div className="tt-piles" style={{ top }}>
      <button
        type="button"
        className={topObj ? `tt-lib tt-lib-top${knownTop?.shared ? "" : " tt-private"}` : "tt-lib"}
        data-motion-anchor={`library:${playerId}`}
        data-known-top={topObj?.name}
        aria-label={
          topObj
            ? `${whose} library, ${library} cards, ${topObj.name} on top${knownTop?.shared ? "" : ", only you see it"}`
            : `${whose} library, ${library} cards`
        }
        onClick={(e) => onView("library", playerId, e.currentTarget)}
        onMouseEnter={topObj ? () => peek(topObj.id, [topNote]) : undefined}
        onMouseLeave={topObj ? () => unpeek(topObj.id) : undefined}
      >
        {topObj && <CardFace obj={topObj} />}
        <span>{library}</span>
      </button>
      <button
        type="button"
        className={gyChoices > 0 ? "tt-gy tt-tgt" : "tt-gy"}
        data-motion-anchor={`graveyard:${playerId}`}
        aria-label={`${whose} graveyard, ${gy.length} cards${gyChoices > 0 ? `, ${gyChoices} you can choose` : ""}`}
        onClick={(e) => onView("graveyard", playerId, e.currentTarget)}
      >
        {gyTop && <CardFace obj={gyTop} />}
        <span>{gy.length}</span>
      </button>
      {ex.length > 0 && (
        <button
          type="button"
          className={exChoices > 0 ? "tt-gy tt-ex tt-tgt" : "tt-gy tt-ex"}
          data-motion-anchor={`exile:${playerId}`}
          aria-label={`${whose} exile, ${ex.length} cards${exChoices > 0 ? `, ${exChoices} you can choose` : ""}`}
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
