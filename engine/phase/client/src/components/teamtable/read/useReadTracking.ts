import { useEffect, useRef } from "react";

import type { GameEvent, GameState, PlayerId } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { checkLines, handMoves, hiddenKnown, nextSlots, verdictText } from "./readModel.ts";
import { useReadStore, type ReadCheck } from "./readStore.ts";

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
 * open or not: loads the match's read, follows their hand (draws age the
 * reads; a card leaving it is noted on its mark), and checks the marks when
 * their whole hand is seen.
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

  // Their hand size after the last update this hook saw, so a new batch of
  // events is measured against the board it started from. A board that
  // changes with no new events (a resync) moves it without grading anything.
  const seenEvents = useRef<readonly GameEvent[] | null>(null);
  const handBefore = useRef<{ key: string; game: number; size: number } | null>(null);
  useEffect(() => {
    if (!ready || !gameState) return;
    const prev = handBefore.current;
    const size = gameState.players[opponent]?.hand.length ?? 0;
    handBefore.current = { key, game: gameNumber, size };
    if (events === seenEvents.current) return;
    seenEvents.current = events;
    const before = prev && prev.key === key && prev.game === gameNumber ? prev.size : null;
    const moves = handMoves(events, gameState, opponent, before);
    if (moves.draws > 0 || moves.left.length > 0 || moves.unseenLeft > 0) useReadStore.getState().noteHandMoves(moves);
  }, [events, gameState, opponent, ready, key, gameNumber]);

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
      const lines = checkLines(read.marks, known.hand, read.draws);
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
