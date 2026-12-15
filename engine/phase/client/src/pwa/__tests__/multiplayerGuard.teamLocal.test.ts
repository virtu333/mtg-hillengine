import { afterEach, describe, expect, it, vi } from "vitest";

const team = vi.hoisted(() => ({ on: true }));
vi.mock("../../config/teamMode", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../config/teamMode")>()),
  isTeamMode: () => team.on,
}));

import type { GameState } from "../../adapter/types";
import { useGameStore } from "../../stores/gameStore";
import {
  deferUntilMultiplayerSessionEnds,
  deferUpdateReloadUntilGamesEnd,
  isLocalTeamGameLive,
  isMultiplayerGameLive,
} from "../multiplayerGuard";

function setLocalGame(waiting: "Priority" | "GameOver" | null): void {
  useGameStore.setState({
    gameMode: waiting ? "ai" : null,
    adapter: waiting ? ({} as never) : null,
    gameState: waiting ? ({ waiting_for: { type: waiting } } as unknown as GameState) : null,
  });
}

describe("a team deployment holds updates for a bot or goldfish game", () => {
  afterEach(() => {
    team.on = true;
    setLocalGame(null);
  });

  it("holds the update reload while a game against the bot is under way", () => {
    setLocalGame("Priority");
    const reload = vi.fn();

    const pending = deferUpdateReloadUntilGamesEnd(reload);

    expect(pending.deferred).toBe(true);
    expect(reload).not.toHaveBeenCalled();
    setLocalGame("GameOver");
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("does not hold other reloads or deep links for a bot game", () => {
    setLocalGame("Priority");
    const chunkReload = vi.fn();

    const pending = deferUntilMultiplayerSessionEnds(chunkReload);

    expect(pending.deferred).toBe(false);
    expect(chunkReload).toHaveBeenCalledTimes(1);
    expect(isMultiplayerGameLive()).toBe(false);
  });

  it("lets the update reload through once the game is over", () => {
    setLocalGame("GameOver");
    const reload = vi.fn();

    expect(deferUpdateReloadUntilGamesEnd(reload).deferred).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("keeps upstream behaviour outside a team deployment", () => {
    team.on = false;
    setLocalGame("Priority");

    expect(isLocalTeamGameLive()).toBe(false);
    expect(deferUpdateReloadUntilGamesEnd(vi.fn()).deferred).toBe(false);
  });
});
