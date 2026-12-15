import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameLogEntry, LogPresentation, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { setTeamProfileName } from "../../../stores/teamIdentity.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { buildReport, canReport, REPORT_LOG_LINES, ReportForm, visibleLogLines } from "../ReportProblem.tsx";

const PUBLIC: LogPresentation = { importance: "Essential", tone: "Neutral", boundary: "None", visibility: "Public" } as LogPresentation;

function entry(seq: number, text: string, presentation: Partial<LogPresentation> = {}, category = "Spell"): GameLogEntry {
  return {
    seq,
    turn: 3,
    phase: "PreCombatMain",
    category,
    segments: [
      { type: "PlayerName", value: { name: "Ana", player_id: 1 } },
      { type: "Text", value: ` ${text}` },
    ],
    presentation: { ...PUBLIC, ...presentation },
  } as GameLogEntry;
}

describe("report a problem", () => {
  const fetchMock = vi.fn(() => Promise.resolve(new Response("{}", { status: 201 })));
  beforeEach(() => {
    vi.stubGlobal("fetch", fetchMock);
    fetchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
    setTeamProfileName("Dave");
    const waitingFor = { type: "NamedChoice", data: { player: 0, options: [] } } as unknown as WaitingFor;
    const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], waiting_for: waitingFor, turn_number: 3 });
    useGameStore.setState({
      gameMode: "online",
      gameState: state,
      waitingFor,
      legalActions: [],
      logHistory: [
        entry(1, "casts Duress"),
        entry(2, "reveals the top card", { visibility: "HiddenInformation" }),
        entry(3, "engine trace", {}, "Debug"),
        entry(4, "draws a card", { importance: "Context" }),
      ],
    });
  });
  afterEach(() => {
    cleanup();
    setTeamProfileName(null);
    vi.unstubAllGlobals();
  });

  it("keeps only log lines the player's own log shows", () => {
    const lines = visibleLogLines(useGameStore.getState().logHistory, 0);
    expect(lines).toHaveLength(2);
    expect(lines[0]).toMatch(/casts Duress$/);
    expect(lines[1]).toMatch(/draws a card$/);
  });

  it("sends at most the last lines of the log", () => {
    const many = Array.from({ length: REPORT_LOG_LINES + 10 }, (_, i) => entry(i, `line ${i}`));
    const lines = visibleLogLines(many, 0);
    expect(lines).toHaveLength(REPORT_LOG_LINES);
    expect(lines.at(-1)).toContain(`line ${REPORT_LOG_LINES + 9}`);
  });

  it("describes the game on this player's screen", () => {
    const report = buildReport(" stuck on a choice ", 0, "ABCD-3");
    expect(report).toMatchObject({ kind: "player", note: "stuck on a choice", key: "ABCD-3", turn: 3, prompt: "NamedChoice", table: "new" });
    expect(report.client).toMatch(/\S/);
    expect(report.log).toHaveLength(2);
  });

  it("is offered only to a signed-in team player", () => {
    expect(canReport()).toBe(true);
    setTeamProfileName(null);
    expect(canReport()).toBe(false);
  });

  it("posts the note with the game details", async () => {
    const onClose = vi.fn();
    render(<ReportForm viewer={0} matchKey="ABCD-3" onClose={onClose} />);
    const send = screen.getByRole("button", { name: "Send" });
    expect((send as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "The blocker prompt never showed" } });
    await act(async () => {
      fireEvent.click(send);
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/auth/table-reports");
    expect(JSON.parse(init.body as string)).toMatchObject({ kind: "player", note: "The blocker prompt never showed", key: "ABCD-3", prompt: "NamedChoice" });
    expect(screen.getByText("Sent")).toBeTruthy();
  });
});
