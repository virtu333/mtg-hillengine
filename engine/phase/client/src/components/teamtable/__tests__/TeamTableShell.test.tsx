import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { setTeamProfileName } from "../../../stores/teamIdentity.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { useTableStore } from "../tableStore.ts";
import { TeamTable } from "../TeamTable.tsx";

vi.mock("../../../game/dispatch.ts", () => ({ dispatchAction: vi.fn(() => Promise.resolve()) }));
vi.mock("../../card/CardImage.tsx", () => ({ CardImage: () => null }));

function table() {
  const waitingFor: WaitingFor = { type: "Priority", data: { player: 0 } };
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
  return render(
    <MemoryRouter initialEntries={["/game/x?mode=online"]}>
      <TeamTable onViewZone={() => {}} onOpenSettings={() => {}} />
    </MemoryRouter>,
  );
}

describe("team table shell", () => {
  beforeEach(() => {
    useMultiplayerStore.setState({ activePlayerId: 0 });
    useTableStore.getState().reset();
  });
  afterEach(() => {
    cleanup();
    setTeamProfileName(null);
  });

  // The test DOM lays nothing out, like a background tab: the container measures 0×0.
  it("draws the stage at a real size before the container has one", () => {
    const { container } = table();
    const stage = container.querySelector<HTMLElement>(".tt-stage");
    expect(stage?.style.width).toBe("1440px");
    expect(stage?.style.transform).toBe("scale(1)");
  });

  it("closes the game menu on a press elsewhere on the table, not on its own button", () => {
    const { container } = table();
    const toggle = screen.getByRole("button", { name: "Game menu" });
    fireEvent.click(toggle);
    expect(screen.getByRole("menu")).toBeInTheDocument();

    fireEvent.pointerDown(screen.getByRole("menuitem", { name: "Settings" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();

    fireEvent.pointerDown(container.querySelector(".tt-stage") as HTMLElement);
    expect(screen.queryByRole("menu")).toBeNull();

    fireEvent.click(toggle);
    fireEvent.pointerDown(toggle);
    fireEvent.click(toggle);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("closes the stops sheet from its own pill and from any other button", async () => {
    table();
    const pill = screen.getByRole("button", { name: "Stops" });
    const settle = () => act(() => new Promise((done) => setTimeout(done, 0)));
    fireEvent.click(pill);
    await settle();
    expect(useTableStore.getState().openPanel).toBe("stops");
    // A browser can redraw the table between the page's own listeners and the
    // pill's, so the sheet has to read as open still when the pill gets the click.
    let atPill: unknown;
    pill.addEventListener("click", () => {
      atPill = useTableStore.getState().openPanel;
    });
    fireEvent.pointerDown(pill);
    fireEvent.click(pill);
    await settle();
    expect(atPill).toBe("stops");
    expect(useTableStore.getState().openPanel).toBeNull();

    fireEvent.click(pill);
    await settle();
    expect(useTableStore.getState().openPanel).toBe("stops");
    const log = screen.getAllByRole("button").find((b) => b !== pill && !b.closest(".tt-sheet") && !b.hasAttribute("aria-expanded"))!;
    fireEvent.pointerDown(log);
    expect(useTableStore.getState().openPanel).toBe("stops");
    fireEvent.click(log);
    await settle();
    expect(useTableStore.getState().openPanel).toBeNull();
  });

  it("opens the report with ! once the profile arrives after the table", () => {
    table();
    act(() => setTeamProfileName("Ana"));
    fireEvent.keyDown(window, { key: "!" });
    expect(useTableStore.getState().openPanel).toBe("report");
  });
});
