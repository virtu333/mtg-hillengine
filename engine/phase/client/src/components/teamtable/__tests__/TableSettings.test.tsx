import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { useMotionPrefs } from "../motion/prefs.ts";
import { useTableStore } from "../tableStore.ts";
import { TeamTable } from "../TeamTable.tsx";

vi.mock("../../../game/dispatch.ts", () => ({ dispatchAction: vi.fn(() => Promise.resolve()) }));
vi.mock("../../card/CardImage.tsx", () => ({ CardImage: () => null }));
vi.mock(import("../motion/sounds.ts"), async (importOriginal) => ({ ...(await importOriginal()), playCue: vi.fn() }));

function table() {
  const waitingFor: WaitingFor = { type: "Priority", data: { player: 0 } };
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
  return render(
    <MemoryRouter initialEntries={["/game/x?mode=online"]}>
      <TeamTable onViewZone={() => {}} />
    </MemoryRouter>,
  );
}

function openSettings() {
  fireEvent.click(screen.getByRole("button", { name: "Game menu" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Settings" }));
  return screen.getByRole("dialog", { name: "Settings" });
}

function row(sheet: HTMLElement, label: string) {
  return within(within(sheet).getByRole("group", { name: label }));
}

describe("team table settings", () => {
  beforeEach(() => {
    useMultiplayerStore.setState({ activePlayerId: 0 });
    useTableStore.getState().reset();
    useMotionPrefs.setState({ level: null, sounds: false });
    usePreferencesStore.setState({
      showOwnerPrintings: true,
      masterVolume: 80,
      masterMuted: false,
      priorityAlertSound: false,
      sfxMuted: false,
      sfxVolume: 70,
      priorityAlertTitle: true,
    });
  });
  afterEach(cleanup);

  it("opens the table's own sheet from the menu, not Phase's dialog", () => {
    table();
    const sheet = openSettings();
    expect(screen.queryByRole("menu")).toBeNull();
    for (const group of ["Play", "Look", "Sound"]) expect(within(sheet).getByRole("region", { name: group })).toBeInTheDocument();
    // Settings that do nothing on this table stay off the sheet.
    for (const hidden of [/language/i, /card size/i, /un-card/i, /ask before/i, /phase settings/i]) {
      expect(within(sheet).queryByText(hidden)).toBeNull();
    }
  });

  it("moved Motion, Sounds and Pay mana out of the game menu and into the sheet", () => {
    table();
    fireEvent.click(screen.getByRole("button", { name: "Game menu" }));
    const menu = screen.getByRole("menu");
    expect(within(menu).queryByText("Motion")).toBeNull();
    expect(within(menu).queryByText("Sounds")).toBeNull();
    expect(within(menu).queryByText("Pay mana")).toBeNull();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Settings" }));
    const sheet = screen.getByRole("dialog", { name: "Settings" });
    expect(within(sheet).getByRole("group", { name: "Pay mana" })).toBeInTheDocument();
  });

  it("writes the same stored values the table reads", () => {
    table();
    const sheet = openSettings();

    fireEvent.click(row(sheet, "Motion").getByRole("button", { name: "Off" }));
    expect(useMotionPrefs.getState().level).toBe("off");

    fireEvent.click(row(sheet, "Card art").getByRole("button", { name: "Mine" }));
    expect(usePreferencesStore.getState().showOwnerPrintings).toBe(false);

    fireEvent.click(row(sheet, "Game sounds").getByRole("button", { name: "On" }));
    expect(useMotionPrefs.getState().sounds).toBe(true);

    const alerts = row(sheet, "Your turn to act");
    fireEvent.click(alerts.getByRole("button", { name: "Sound" }));
    fireEvent.click(alerts.getByRole("button", { name: "Tab title" }));
    expect(usePreferencesStore.getState().priorityAlertSound).toBe(true);
    expect(usePreferencesStore.getState().priorityAlertTitle).toBe(false);
    expect(alerts.getByRole("button", { name: "Sound" })).toHaveAttribute("aria-pressed", "true");
  });

  it("the slider sets the volume; a muted player moving it up is unmuted", () => {
    usePreferencesStore.setState({ masterMuted: true });
    table();
    const slider = within(openSettings()).getByRole("slider", { name: "Volume" });
    expect(slider).toHaveValue("0");
    fireEvent.change(slider, { target: { value: "40" } });
    expect(usePreferencesStore.getState()).toMatchObject({ masterMuted: false, masterVolume: 40 });
    fireEvent.change(slider, { target: { value: "0" } });
    expect(usePreferencesStore.getState().masterVolume).toBe(0);
  });

  it("Sound shows off while sound effects are muted, and turning it on lets them play", () => {
    usePreferencesStore.setState({ priorityAlertSound: true, sfxMuted: true, sfxVolume: 0 });
    table();
    const sound = row(openSettings(), "Your turn to act").getByRole("button", { name: "Sound" });
    expect(sound).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(sound);
    expect(usePreferencesStore.getState()).toMatchObject({ priorityAlertSound: true, sfxMuted: false, sfxVolume: 70 });
    expect(sound).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(sound);
    expect(usePreferencesStore.getState().priorityAlertSound).toBe(false);
  });

  it("puts focus inside when it opens", () => {
    table();
    openSettings();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Close settings" }));
  });

  it("a muted player sees the slider at zero", () => {
    usePreferencesStore.setState({ masterMuted: true });
    table();
    expect(within(openSettings()).getByRole("slider", { name: "Volume" })).toHaveValue("0");
  });

  it("Stops and Keys open their own sheets in place of Settings", () => {
    table();
    fireEvent.click(within(openSettings()).getByRole("button", { name: "Edit" }));
    expect(useTableStore.getState().openPanel).toBe("stops");
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();

    fireEvent.click(within(openSettings()).getByRole("button", { name: "Show" }));
    expect(useTableStore.getState().openPanel).toBe("keys");
  });

  it("closes on Esc, on its close button, and on a press elsewhere, but not on a press inside it", () => {
    const { container } = table();
    let sheet = openSettings();
    fireEvent.pointerDown(row(sheet, "Motion").getByRole("button", { name: "Reduced" }));
    fireEvent.click(row(sheet, "Motion").getByRole("button", { name: "Reduced" }));
    expect(screen.getByRole("dialog", { name: "Settings" })).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();

    sheet = openSettings();
    fireEvent.click(within(sheet).getByRole("button", { name: "Close settings" }));
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();

    openSettings();
    fireEvent.pointerDown(container.querySelector(".tt-stage") as HTMLElement);
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
  });
});
