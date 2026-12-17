import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { isWaitingForHandled } from "../../../game/waitingForRegistry.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { TriggerOrderModal } from "../TriggerOrderModal.tsx";

function orderTriggersPrompt(
  sourceNames: [string, string],
  descriptions?: [string, string],
): WaitingFor {
  return {
    type: "OrderTriggers",
    data: {
      player: 0,
      triggers: sourceNames.map((sourceName, index) => ({
        source_id: index + 1,
        source_name: sourceName,
        description: descriptions?.[index] ?? `${sourceName} triggered ability`,
      })),
    },
  };
}

describe("TriggerOrderModal", () => {
  afterEach(() => {
    // Unmount first: resetting the store under a mounted dialog schedules a
    // redraw that can run after the test environment is torn down
    // ("ReferenceError: window is not defined").
    cleanup();
    useGameStore.setState({
      waitingFor: null,
      dispatch: vi.fn().mockResolvedValue([]),
    });
  });

  it("is registered as a handled WaitingFor prompt", () => {
    expect(isWaitingForHandled(orderTriggersPrompt(["Dina", "Mazirek"]))).toBe(true);
  });

  it("resets local order when a same-sized engine prompt replaces the current one", async () => {
    const dispatch = vi.fn().mockResolvedValue([]);
    useGameStore.setState({
      waitingFor: orderTriggersPrompt(["Dina", "Mazirek"]),
      dispatch,
    });

    render(<TriggerOrderModal />);

    fireEvent.click(screen.getAllByRole("button", { name: "Move down" })[0]);

    useGameStore.setState({
      waitingFor: orderTriggersPrompt(["Soul Warden", "Ajani's Pridemate"]),
    });

    await waitFor(() => {
      const triggers = screen.getAllByRole("listitem");
      expect(triggers[0]).toHaveTextContent("Ajani's Pridemate");
      expect(triggers[1]).toHaveTextContent("Soul Warden");
    });

    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));

    expect(dispatch).toHaveBeenCalledWith({
      type: "OrderTriggers",
      data: { order: [0, 1] },
    });
  });

  it("lists the stack top first: the trigger at the top of the list is placed last, so it resolves first", () => {
    const dispatch = vi.fn().mockResolvedValue([]);
    useGameStore.setState({
      waitingFor: orderTriggersPrompt(["Dina", "Mazirek"]),
      dispatch,
    });

    render(<TriggerOrderModal />);

    const dialog = screen.getByRole("dialog");
    const text = dialog.textContent ?? "";
    expect(text.indexOf("Resolves first")).toBeLessThan(text.indexOf("Resolves last"));
    expect(text).not.toContain("CR 405");

    // Put Dina at the top of the list: she should resolve first, so she goes
    // on the stack last (engine index 0 = placed first).
    const before = screen.getAllByRole("listitem");
    expect(before[0]).toHaveTextContent("Mazirek");
    fireEvent.click(screen.getAllByRole("button", { name: "Move up" })[1]);
    expect(screen.getAllByRole("listitem")[0]).toHaveTextContent("Dina");

    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
    expect(dispatch).toHaveBeenCalledWith({
      type: "OrderTriggers",
      data: { order: [1, 0] },
    });
  });

  it("renders mana symbols in trigger descriptions", () => {
    useGameStore.setState({
      waitingFor: orderTriggersPrompt(
        ["Llanowar Elves", "Soul Warden"],
        ["{T}: Add {G}.", "Whenever another creature enters, gain 1 life."],
      ),
      dispatch: vi.fn().mockResolvedValue([]),
    });

    render(<TriggerOrderModal />);

    expect(screen.getAllByAltText("T").length).toBeGreaterThan(0);
    expect(screen.getAllByAltText("G").length).toBeGreaterThan(0);
  });
});
