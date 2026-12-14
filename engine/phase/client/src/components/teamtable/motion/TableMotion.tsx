import "./motion.css";

import { useLayoutEffect, useRef } from "react";

import { usePerspectivePlayerId } from "../../../hooks/usePlayerId.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { motionDirector } from "./motionDirector.ts";
import { useMotionLevel } from "./prefs.ts";
import { useTableSounds } from "./sounds.ts";

/**
 * The team table's motion layer. Mount it as the last child of the table's
 * stage. It draws nothing that takes clicks: departing cards, life changes
 * and flights between piles go in this layer, which has pointer-events: none.
 */
export function TableMotion() {
  const layerRef = useRef<HTMLDivElement>(null);
  const gameState = useGameStore((s) => s.gameState);
  const viewer = usePerspectivePlayerId();
  const level = useMotionLevel();
  const levelRef = useRef(level);
  levelRef.current = level;
  const viewerRef = useRef(viewer);
  useTableSounds();

  useLayoutEffect(() => {
    const layer = layerRef.current;
    const stage = layer?.parentElement;
    if (!layer || !stage) return;
    motionDirector.attach(stage, layer);
    // Runs inside the store's set(), before React draws the new board, so the
    // director can see where everything still is.
    const unsubscribe = useGameStore.subscribe((state, prev) => {
      if (state.gameState === prev.gameState) return;
      motionDirector.before(prev.gameState, state.gameState, state.events !== prev.events ? state.events : [], levelRef.current);
    });
    return () => {
      unsubscribe();
      motionDirector.detach();
    };
  }, []);

  useLayoutEffect(() => {
    // Seeing the board from the other seat is a new picture, not a move.
    const sameSeat = viewerRef.current === viewer;
    viewerRef.current = viewer;
    motionDirector.after(gameState, viewer, sameSeat ? levelRef.current : "off");
  }, [gameState, viewer]);

  return <div ref={layerRef} className="tt-motion" aria-hidden="true" />;
}
