/**
 * A goldfish game (an opponent that does nothing) ends with the one number a
 * player practising a deck wants: the turn of theirs it won on.
 */
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { MemoryRouter } from "react-router";
import { MotionGlobalConfig } from "framer-motion";

import { GameOverScreen } from "../GamePage";
import { gameStateFactory } from "../../test/factories/gameStateFactory";
import { setGameStoreForTest } from "../../test/helpers/gameStoreHelpers";
import { useGameStore } from "../../stores/gameStore";

function renderGameOver(difficulty: string, winner: number) {
  const built = gameStateFactory.withPlayers(0, 1).gameOver(winner).build();
  const gameState = {
    ...built,
    turn_number: 9,
    players: built.players.map((p) => ({ ...p, turns_taken: p.id === 0 ? 5 : 4 })),
  };
  setGameStoreForTest({ gameState });
  return render(
    <MemoryRouter initialEntries={[`/game/test-game?mode=ai&difficulty=${difficulty}`]}>
      <GameOverScreen winner={winner} mode="ai" seatMode="ai" />
    </MemoryRouter>,
  );
}

describe("GameOverScreen — goldfish result", () => {
  beforeEach(() => {
    MotionGlobalConfig.skipAnimations = true;
  });

  afterEach(() => {
    MotionGlobalConfig.skipAnimations = false;
    cleanup();
    useGameStore.getState().reset();
  });

  it("names the player's own turn the deck won on", async () => {
    renderGameOver("Goldfish", 0);
    expect(await screen.findByText("Won on your turn 5")).toBeInTheDocument();
    expect(screen.queryByText("Turns: 9")).toBeNull();
  });

  it("keeps the game's turn count against a real AI", async () => {
    renderGameOver("Medium", 0);
    expect(await screen.findByText("Turns: 9")).toBeInTheDocument();
  });

  it("keeps the game's turn count when the goldfish game is lost", async () => {
    renderGameOver("Goldfish", 1);
    expect(await screen.findByText("Turns: 9")).toBeInTheDocument();
  });
});
