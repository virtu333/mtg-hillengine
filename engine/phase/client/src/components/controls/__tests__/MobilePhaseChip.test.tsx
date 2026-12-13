import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useGameStore } from "../../../stores/gameStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { buildGameState } from "../../../test/factories/gameStateFactory.ts";
import { MobilePhaseChip } from "../MobilePhaseChip.tsx";

describe("MobilePhaseChip", () => {
  beforeEach(() => {
    // Factory default: phase PreCombatMain, active_player 0.
    useGameStore.setState({ gameState: buildGameState() });
    usePreferencesStore.setState({ phaseStops: [] });
  });

  afterEach(() => {
    cleanup();
  });

  it("shows the current phase name", () => {
    render(<MobilePhaseChip />);

    expect(
      screen.getByRole("button", { name: /Current phase: Main Phase 1\./ }),
    ).toHaveTextContent("Main Phase 1");
  });

  it("shows the short phase name when compact, in its text and its accessible name", () => {
    render(<MobilePhaseChip compact />);

    // The visible label stays inside the accessible name (WCAG 2.5.3), so a
    // speech-input user can say what the chip shows.
    const chip = screen.getByRole("button", { name: /Current phase: Main 1\./ });
    expect(chip).toHaveTextContent("Main 1");
    expect(chip).not.toHaveTextContent("Main Phase 1");
  });

  it("opens a sheet listing every turn step, including ones absent from the desktop strips", () => {
    render(<MobilePhaseChip />);
    fireEvent.click(screen.getByRole("button", { name: /Current phase/ }));

    expect(screen.getByText("Turn phases")).toBeInTheDocument();
    // Untap grants no priority (CR 502.4): the sheet names it as information,
    // not as a step that can hold a stop. Cleanup can have a priority window.
    expect(screen.getByText(/Untap step/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Untap step/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Cleanup step, Your turns" })).toBeInTheDocument();
  });

  it("sets your-turn and opponents'-turn stops separately from the sheet", () => {
    render(<MobilePhaseChip />);
    fireEvent.click(screen.getByRole("button", { name: /Current phase/ }));

    const mine = screen.getByRole("button", { name: "First main phase, Your turns" });
    const theirs = screen.getByRole("button", { name: "First main phase, Opponents' turns" });
    expect(mine).toHaveAttribute("aria-pressed", "false");
    expect(theirs).toHaveAttribute("aria-pressed", "false");

    fireEvent.click(theirs);
    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "PreCombatMain", scope: "OpponentsTurns" },
    ]);
    expect(theirs).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(mine);
    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "PreCombatMain", scope: "AllTurns" },
    ]);

    fireEvent.click(theirs);
    fireEvent.click(mine);
    expect(usePreferencesStore.getState().phaseStops).toEqual([]);
  });

  it("marks the chip with the current phase's stop, colored by scope", () => {
    // Factory default phase is PreCombatMain — arm a stop on it.
    usePreferencesStore.setState({
      phaseStops: [{ phase: "PreCombatMain", scope: "OwnTurn" }],
    });
    const { container } = render(<MobilePhaseChip />);

    expect(container.querySelector(".bg-emerald-400")).not.toBeNull();
  });

  it("does not mark the chip for stops on other phases", () => {
    usePreferencesStore.setState({
      phaseStops: [{ phase: "End", scope: "AllTurns" }],
    });
    const { container } = render(<MobilePhaseChip />);

    expect(container.querySelector(".bg-amber-400")).toBeNull();
  });

  it("keeps Enter and Space on the phase chip away from the table's shortcuts", () => {
    const outer = vi.fn();
    render(
      <div onKeyDown={outer}>
        <MobilePhaseChip />
      </div>,
    );
    const chip = screen.getByRole("button", { name: /Current phase/ });
    fireEvent.keyDown(chip, { key: "Enter" });
    fireEvent.keyDown(chip, { key: " " });
    expect(outer).not.toHaveBeenCalled();
    fireEvent.keyDown(chip, { key: "Escape" });
    expect(outer).toHaveBeenCalledTimes(1);
  });
});
