import { beforeEach, describe, expect, it } from "vitest";

import type { GameState } from "../../adapter/types";
import { usePreferencesStore } from "../preferencesStore";
import { resetTeamStopsSeedForTest, seedTeamStops, TEAM_STOPS } from "../teamStops";

const game = (fixed: boolean) =>
  ({ format_config: { fixed_stops: fixed } }) as unknown as GameState;

describe("seedTeamStops", () => {
  beforeEach(() => {
    resetTeamStopsSeedForTest();
    usePreferencesStore.getState().setPhaseStops([]);
  });

  it("gives a player with no stops the team set in a fixed-stops game", () => {
    seedTeamStops(game(true), 1);
    expect(usePreferencesStore.getState().phaseStops).toEqual(TEAM_STOPS);
  });

  it("leaves other games and existing stops alone", () => {
    seedTeamStops(game(false), 1);
    expect(usePreferencesStore.getState().phaseStops).toEqual([]);

    const mine = [{ phase: "End" as const, scope: "AllTurns" as const }];
    usePreferencesStore.getState().setPhaseStops(mine);
    seedTeamStops(game(true), 2);
    expect(usePreferencesStore.getState().phaseStops).toEqual(mine);
  });

  it("seeds once per game, so clearing stops mid-game sticks", () => {
    seedTeamStops(game(true), 3);
    usePreferencesStore.getState().setPhaseStops([]);
    seedTeamStops(game(true), 3);
    expect(usePreferencesStore.getState().phaseStops).toEqual([]);
  });

  it("stops on your own declare attackers step, before blocks", () => {
    expect(TEAM_STOPS).toContainEqual({ phase: "DeclareAttackers", scope: "AllTurns" });
  });

  it("moves a player still on the first preset to the current one", () => {
    usePreferencesStore.getState().setPhaseStops([
      { phase: "Upkeep", scope: "OpponentsTurns" },
      { phase: "BeginCombat", scope: "OpponentsTurns" },
      { phase: "DeclareAttackers", scope: "OpponentsTurns" },
      { phase: "DeclareBlockers", scope: "AllTurns" },
      { phase: "End", scope: "OpponentsTurns" },
    ]);
    seedTeamStops(game(true), 4);
    expect(usePreferencesStore.getState().phaseStops).toEqual(TEAM_STOPS);
  });
});
