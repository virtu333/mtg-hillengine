import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameState, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { TableSideboard } from "../TableSideboard.tsx";

const dispatchMock = vi.fn((_action: unknown) => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (action: unknown) => dispatchMock(action),
}));
vi.mock("../../card/CardImage.tsx", () => ({ CardImage: () => null }));
vi.mock("../NamedArt.tsx", () => ({ NamedArt: () => null }));
vi.mock("../GameNotes.tsx", () => ({
  gameNotesKey: () => "ABCD-3",
  GameNotes: ({ game, lost }: { game: number; lost: boolean }) => <span>{`Notes on game ${game}${lost ? ", lost" : ""}`}</span>,
}));
vi.mock("../../../services/scryfall.ts", () => ({
  fetchCardData: (name: string) =>
    Promise.resolve({
      name,
      mana_cost: "",
      cmc: name === "Island" ? 0 : 2,
      type_line: name === "Island" ? "Basic Land — Island" : "Instant",
      colors: name === "Island" ? [] : ["U"],
      color_identity: [],
    }),
}));

const entry = (name: string, count: number) => ({ card: { name }, count });
const pool = {
  player: 0,
  registered_main: [entry("Island", 20), entry("Spell Snare", 4), entry("Opt", 36)],
  registered_sideboard: [entry("Negate", 3)],
  current_main: [entry("Island", 20), entry("Spell Snare", 4), entry("Opt", 36)],
  current_sideboard: [entry("Negate", 3)],
};

function show(data: Partial<Extract<WaitingFor, { type: "BetweenGamesSideboard" }>["data"]>, extra: Partial<GameState> = {}) {
  const waitingFor: WaitingFor = {
    type: "BetweenGamesSideboard",
    data: { pending: [{ player: 0, min_main_deck_size: 60, max_sideboard_size: 15 }, { player: 1, min_main_deck_size: 60, max_sideboard_size: 15 }], game_number: 2, score: { p0_wins: 0, p1_wins: 1, draws: 0 }, ...data },
  };
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    deck_pools: [pool],
    ...extra,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor });
  return render(<TableSideboard opponent={1} opponentName="Ana" />);
}

describe("team table sideboarding", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(() => cleanup());

  it("swaps one card and sends both lists on Ready", async () => {
    show({});
    expect(screen.getByText("Ana leads 1–0")).toBeInTheDocument();
    expect(screen.getByText("Ana is sideboarding")).toBeInTheDocument();
    // Columns settle once the card data is in.
    expect(await screen.findByText("Lands")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Move one Spell Snare to the sideboard" }));
    expect(screen.getByRole("button", { name: "Add 1" })).toBeDisabled();
    fireEvent.click(screen.getAllByRole("button", { name: "Bring in one Negate" })[0]);
    expect(screen.getByText("+1 −1")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Ready" }));
    expect(dispatchMock).toHaveBeenCalledWith({
      type: "SubmitSideboard",
      data: {
        main: [{ name: "Island", count: 20 }, { name: "Spell Snare", count: 3 }, { name: "Opt", count: 36 }, { name: "Negate", count: 1 }],
        sideboard: [{ name: "Negate", count: 2 }, { name: "Spell Snare", count: 1 }],
      },
    });
  });

  it("holds the lists still while Ready is on its way, and frees them if the game refuses it", async () => {
    // A refusal comes back as an answer, not a thrown error (game/dispatch.ts).
    let answer: () => void = () => {};
    dispatchMock.mockImplementationOnce(() => new Promise<void>((resolve) => { answer = resolve; }));
    show({});
    expect(await screen.findByText("Lands")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Ready" }));
    // A slow connection: the game hasn't answered yet.
    const out = screen.getByRole("button", { name: "Move one Spell Snare to the sideboard" });
    expect(out).toBeDisabled();
    fireEvent.click(out);
    expect(screen.getAllByRole("button", { name: "Bring in one Negate" })[0]).toBeDisabled();
    expect(screen.getByRole("button", { name: "Reset to game 1" })).toBeDisabled();
    expect(screen.getByText("Same deck as game 1")).toBeInTheDocument();

    await act(async () => answer());
    expect(screen.getByRole("button", { name: "Move one Spell Snare to the sideboard" })).toBeEnabled();
  });

  // The card that slides into the place of the last copy taken out sits under a
  // pointer that is already pressing again.
  it("a double-click takes two copies of one card, never the card beside it", async () => {
    show({});
    expect(await screen.findByText("Lands")).toBeInTheDocument();
    const bringNegate = () => screen.getAllByRole("button", { name: "Bring in one Negate" })[0];
    fireEvent.click(bringNegate(), { detail: 1 });
    fireEvent.click(bringNegate(), { detail: 2 });
    expect(screen.getByText("+2 −0")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Move one Spell Snare to the sideboard" }), { detail: 2 });
    expect(screen.getByText("+2 −0")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Move one Spell Snare to the sideboard" }), { detail: 1 });
    expect(screen.getByText("+2 −1")).toBeInTheDocument();
  });

  it("asks why game 1 was lost, also after a reload while boarding", () => {
    show({}, { match_games: [{ game_number: 1, starting_player: 0, winner: 1, turns: 7 }] });
    expect(screen.getByText("Notes on game 1, lost")).toBeInTheDocument();
    cleanup();
    show({ score: { p0_wins: 1, p1_wins: 0, draws: 0 } }, { match_games: [{ game_number: 1, starting_player: 0, winner: 0, turns: 7 }] });
    expect(screen.getByText("Notes on game 1")).toBeInTheDocument();
  });

  it("leaves play or draw for after sideboarding: Ready works for the chooser", () => {
    show({ play_draw_chooser: 0 });
    expect(screen.queryByRole("group", { name: "Play or draw" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Ready" }));
    expect(dispatchMock).toHaveBeenCalledWith(expect.objectContaining({ type: "SubmitSideboard" }));
  });

  it("waits once ready and lets the player take the lists back", () => {
    show({ pending: [{ player: 1, min_main_deck_size: 60, max_sideboard_size: 15 }], play_draw_chooser: 1 });
    expect(screen.getByRole("button", { name: "Waiting for Ana" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Change" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "WithdrawSideboard" });
  });
});
