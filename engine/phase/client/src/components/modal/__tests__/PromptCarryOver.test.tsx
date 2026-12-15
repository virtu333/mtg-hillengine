import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ModalChoice, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { buildGameState, buildPendingCast } from "../../../test/factories/gameStateFactory.ts";
import { CardChoiceModal } from "../CardChoiceModal.tsx";
import { ModeChoiceModal } from "../ModeChoiceModal.tsx";
import { NamedChoiceModal } from "../NamedChoiceModal.tsx";

const dispatchMock = vi.fn();
vi.mock("../../../hooks/useGameDispatch.ts", () => ({ useGameDispatch: () => dispatchMock }));

function setWaitingFor(waitingFor: WaitingFor) {
  const gameState = buildGameState({ objects: {}, priority_player: 0, waiting_for: waitingFor });
  useGameStore.setState({ gameMode: "online", gameState, waitingFor, dispatch: dispatchMock, legalActions: [] });
}

const twoOfThree = (descriptions: string[]): ModalChoice => ({
  min_choices: 2, max_choices: 2, mode_count: 3, mode_descriptions: descriptions, allow_repeat_modes: false,
});
const modeChoice = (descriptions: string[]) => ({
  type: "ModeChoice",
  data: { player: 0, modal: twoOfThree(descriptions), pending_cast: buildPendingCast() },
}) as unknown as WaitingFor;
const manaColor = (options: string[]) => ({
  type: "ChooseManaColor",
  data: { player: 0, choice: { type: "SingleColor", data: { options } }, context: { type: "ManaAbility", data: {} } },
}) as unknown as WaitingFor;

describe("a choice made for one prompt is not carried to the next", () => {
  beforeEach(() => {
    dispatchMock.mockReset();
    dispatchMock.mockResolvedValue(undefined);
  });
  afterEach(() => cleanup());

  it("mode choice: a spell cancelled with Escape leaves nothing picked for the next spell", () => {
    setWaitingFor(modeChoice(["Draw a card.", "Gain 3 life.", "Scry 2."]));
    render(<ModeChoiceModal />);
    fireEvent.click(screen.getByText("Gain 3 life."));
    // Escape: the cast is cancelled by the keyboard handler, not the modal.
    act(() => setWaitingFor({ type: "Priority", data: { player: 0 } } as WaitingFor));
    act(() => setWaitingFor(modeChoice(["Deal 2 damage.", "Destroy an artifact.", "Exile a card."])));
    fireEvent.click(screen.getByText("Deal 2 damage."));
    const confirm = screen.getAllByRole("button").find((b) => /confirm|cast|choose/i.test(b.textContent ?? ""));
    if (confirm) fireEvent.click(confirm);
    // Only one mode was picked on this spell, so nothing can be sent yet.
    expect(dispatchMock).not.toHaveBeenCalledWith({ type: "SelectModes", data: { indices: [0, 1] } });
  });

  it("mana color: a color picked for the last prompt is not confirmed for this one", () => {
    setWaitingFor(manaColor(["White", "Blue"]));
    const { rerender } = render(<CardChoiceModal />);
    fireEvent.click(screen.getByRole("button", { name: "Blue" }));
    act(() => setWaitingFor(manaColor(["Red", "Green"])));
    rerender(<CardChoiceModal />);
    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
    expect(dispatchMock).not.toHaveBeenCalled();
  });

  it("opponent choice: the opponent picked for one permanent is not reused for the next", () => {
    const data = (subject: number, options: string[]) => ({
      player: 0, decision_subject_id: subject,
      choice_type: { Opponent: { restriction: null, distinctness: "DistinctFromPriorChoices" } }, options,
    }) as unknown as Extract<WaitingFor, { type: "NamedChoice" }>["data"];
    const { rerender } = render(<NamedChoiceModal data={data(44, ["1", "2", "3"])} />);
    fireEvent.click(screen.getAllByRole("button").find((b) => b.textContent?.includes("2"))!);
    rerender(<NamedChoiceModal data={data(45, ["1", "3"])} />);
    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
    expect(dispatchMock).not.toHaveBeenCalled();
  });
});
