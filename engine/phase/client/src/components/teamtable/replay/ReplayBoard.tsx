import "../teamTable.css";

import { useLayoutEffect, useRef, useState } from "react";

import type { ObjectId, PlayerId } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { ZoneViewer } from "../../zone/ZoneViewer.tsx";
import { Battlefield } from "../Battlefield.tsx";
import { CardFace } from "../CardFace.tsx";
import { Hand, KnownHand, OpenCards, OpponentHand } from "../Hand.tsx";
import { Peek } from "../Peek.tsx";
import { Piles, Plate, type ZoneName } from "../Plates.tsx";
import { StackColumn } from "../StackColumn.tsx";
import { STEPS_TOP, STRIP, stepsRoom } from "../StepStrip.tsx";
import { useTableStore } from "../tableStore.ts";

/** The team table's design size and side margins (TeamTable.tsx). */
const DESIGN_W = 1440;
const DESIGN_H = 900;
const MIN_W = 1280;
const SIDE = 290;

/** Fit the 1440×900 board into its box, as the live table does. */
function useStage(ref: React.RefObject<HTMLDivElement | null>) {
  const [box, setBox] = useState({ w: DESIGN_W, h: DESIGN_H });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setBox({ w: el.clientWidth, h: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
  const w = box.w > 0 ? box.w : DESIGN_W;
  const h = box.h > 0 ? box.h : DESIGN_H;
  let scale = h / DESIGN_H;
  if (w / scale < MIN_W) scale = w / MIN_W;
  return { scale, width: w / scale, height: h / scale };
}

const NO_HAND: ObjectId[] = [];

/** The far player's hand face up, for the both-hands view after the match. */
function OpenFarHand({ playerId, name }: { playerId: PlayerId; name: string }) {
  const hand = useGameStore((s) => s.gameState?.players[playerId]?.hand ?? NO_HAND);
  const objects = useGameStore((s) => s.gameState?.objects);
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  return (
    <div
      data-testid="replay-far-hand"
      className="tt-ohand"
    >
      {hand.map((id, i) => {
        const obj = objects?.[id];
        return (
          <div
            key={`${i}:${id}`}
            className="tt-back tt-known rv-open"
            data-known-card={obj?.name}
            aria-label={obj ? `${obj.name}, in ${name}'s hand` : `A card in ${name}'s hand`}
            style={{ ["--n" as string]: i - (hand.length - 1) / 2 }}
            onMouseEnter={obj ? () => peek(obj.id, [`In ${name}'s hand.`]) : undefined}
            onMouseLeave={obj ? () => unpeek(obj.id) : undefined}
          >
            {obj && <CardFace obj={obj} size="small" />}
          </div>
        );
      })}
    </div>
  );
}

function OpenFarNames({ playerId, name }: { playerId: PlayerId; name: string }) {
  const hand = useGameStore((s) => s.gameState?.players[playerId]?.hand ?? NO_HAND);
  const objects = useGameStore((s) => s.gameState?.objects);
  return <OpenCards cards={hand.map((id) => objects?.[id]).filter((o) => o != null)} note={`In ${name}'s hand.`} />;
}

export interface ReplayBoardProps {
  /** The seat drawn at the bottom. */
  near: PlayerId;
  names: readonly [string, string];
  /** Both hands face up. */
  bothHands: boolean;
  /** Who acted on this step: their plate is ringed. */
  acting?: PlayerId;
}

/**
 * The team table, read only, for the board on the current replay step. It
 * reuses the live table's pieces (they read `useGameStore`, which the page
 * fills in spectate mode), without the pass controls, prompts and menus.
 */
export function ReplayBoard({ near, names, bothHands, acting }: ReplayBoardProps) {
  const ref = useRef<HTMLDivElement>(null);
  const stage = useStage(ref);
  const gameState = useGameStore((s) => s.gameState);
  const [zone, setZone] = useState<{ zone: ZoneName; playerId: PlayerId } | null>(null);
  const far = (near === 0 ? 1 : 0) as PlayerId;
  const nameOf = (p: PlayerId) => names[p] ?? `Player ${p + 1}`;
  const onView = (z: ZoneName, playerId: PlayerId) => setZone({ zone: z, playerId });
  if (!gameState) return <div ref={ref} className="tt rv-board" />;
  const active = gameState.active_player;
  const cur = STRIP.findIndex((s) => s.phase === gameState.phase);
  const handOf = (p: PlayerId) => gameState.players[p]?.hand.length ?? 0;
  return (
    <div ref={ref} className="tt rv-board" data-team-table="">
      <div className="tt-stage" style={{ width: stage.width, height: stage.height, transform: `scale(${stage.scale})` }}>
        <Plate
          playerId={far}
          name={nameOf(far)}
          sub={`Hand ${handOf(far)}`}
          top={16}
          near={false}
          hasPriority={acting === far}
          turn={active === far}
          hand={bothHands ? <OpenFarHand playerId={far} name={nameOf(far)} /> : <OpponentHand playerId={far} />}
          open={bothHands ? <OpenFarNames playerId={far} name={nameOf(far)} /> : <KnownHand playerId={far} />}
        />
        <Piles playerId={far} whose={`${nameOf(far)}'s`} top={92} onView={onView} />
        <Battlefield near={near} far={far} stageWidth={stage.width} sideInset={SIDE} />

        <div className="tt-turnline" style={{ top: 318 }}>
          <span className="tt-turn" data-turn={active === near ? "mine" : "theirs"}>
            {nameOf(active)}'s turn {gameState.turn_number}
          </span>
        </div>
        <div className="tt-steps" style={{ top: STEPS_TOP, ...stepsRoom(stage.width) }}>
          <div className="tt-strip" data-turn={active === near ? "mine" : "theirs"}>
            {STRIP.map((s, i) => (
              <span key={s.phase} data-step={s.phase} className={`tt-stp${i === cur ? " cur" : ""}`}>
                {s.label}
              </span>
            ))}
          </div>
        </div>

        <Piles playerId={near} whose={`${nameOf(near)}'s`} top={716} onView={onView} />
        <Plate playerId={near} name={nameOf(near)} sub={`Hand ${handOf(near)}`} top={816} near hasPriority={acting === near} turn={active === near} />
        <StackColumn top={150} near={near} nameOf={nameOf} />
        <Hand playerId={near} stageWidth={stage.width} top={722} />
        <Peek top={170} />
      </div>
      {zone && <ZoneViewer zone={zone.zone} playerId={zone.playerId} onClose={() => setZone(null)} />}
    </div>
  );
}
