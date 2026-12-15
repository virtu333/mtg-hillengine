import { useEffect, useRef } from "react";

import type { GameEvent, GameState, PlayerId } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { checkLines, hiddenKnown, nextSlots, publicCards, verdictText } from "./readModel.ts";
import { useReadStore, type ReadCheck } from "./readStore.ts";

/** How many cards `player` drew in a batch of events. */
export function drawsIn(events: readonly GameEvent[], player: PlayerId): number {
  let count = 0;
  for (const event of events) {
    if (event.type === "CardDrawn" && event.data.player_id === player) count += 1;
  }
  return count;
}

/** The card that showed their hand, when the prompt names one. */
export function revealSource(gameState: GameState, player: PlayerId): string | null {
  const waiting = gameState.waiting_for;
  if (waiting?.type !== "RevealChoice") return null;
  const choice = waiting.data.hand_choice;
  if (!choice || choice.hand_owner !== player) return null;
  return gameState.objects[choice.source_id]?.name ?? null;
}

/**
 * Keeps the read panel's state in step with the game, whether the panel is
 * open or not: loads the match's read, counts their draws (reads age with
 * them), and checks the marks when their whole hand is seen.
 */
export function useReadTracking({ opponent, me, active, enabled }: { opponent: PlayerId; me: PlayerId; active: (p: PlayerId) => string; enabled: boolean }): void {
  const gameId = useGameStore((s) => s.gameId);
  const gameState = useGameStore((s) => s.gameState);
  const events = useGameStore((s) => s.events);
  const gameNumber = gameState?.game_number ?? 1;
  const load = useReadStore((s) => s.load);
  const loadedKey = useReadStore((s) => s.key);
  const loadedGame = useReadStore((s) => s.game);
  const key = `${gameId ?? "local"}:${me}`;
  const ready = enabled && loadedKey === key && loadedGame === gameNumber;

  useEffect(() => {
    if (enabled) load(key, gameNumber);
  }, [load, key, gameNumber, enabled]);

  const seenEvents = useRef<readonly GameEvent[] | null>(null);
  useEffect(() => {
    if (!ready || events === seenEvents.current) return;
    seenEvents.current = events;
    const drawn = drawsIn(events, opponent);
    if (drawn > 0) useReadStore.getState().addDraws(drawn);
  }, [events, opponent, ready]);

  const activeName = useRef(active);
  activeName.current = active;
  const prevUnknown = useRef<{ key: string; game: number; unknown: number } | null>(null);
  useEffect(() => {
    if (!ready || !gameState) return;
    const known = hiddenKnown(gameState, opponent, me);
    const unknown = known.unknownInHand;
    const prev = prevUnknown.current;
    prevUnknown.current = { key, game: gameNumber, unknown };
    if (!prev || prev.key !== key || prev.game !== gameNumber) return;
    const store = useReadStore.getState();
    const read = store.games[store.game];
    if (!read) return;
    if (unknown === 0 && known.handSize > 0 && prev.unknown > 0) {
      const seen = publicCards(gameState, opponent);
      const lines = checkLines(read.marks, known.hand, seen, read.draws);
      const source = revealSource(gameState, opponent) ?? "Their hand";
      const check: ReadCheck = { source, turn: gameState.turn_number, lines };
      const note = lines.length
        ? {
            turn: gameState.turn_number,
            who: activeName.current(gameState.active_player),
            text: `${source}: ${lines.map((line) => `${line.name}, ${verdictText(line).toLowerCase()}`).join("; ")}.`,
          }
        : null;
      store.applyCheck(check, note);
      return;
    }
    const slots = nextSlots(read.slots, prev.unknown, unknown, gameState.turn_number);
    if (JSON.stringify(slots) !== JSON.stringify(read.slots)) store.setSlots(slots);
  }, [gameState, opponent, me, key, gameNumber, ready]);
}
