import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { installDecisionInputGuard } from "../decisionInputGuard.ts";

const prompt = (n: number) => ({ type: "OptionalEffectChoice", data: { player: 0, n } }) as unknown as WaitingFor;
const show = (w: WaitingFor) => useGameStore.setState({ waitingFor: w });

describe("one physical input answers one decision", () => {
  let uninstall: () => void;
  const onYes = vi.fn();
  const onKey = vi.fn();
  const keyListener = (e: KeyboardEvent) => onKey(e.key);
  beforeEach(() => {
    uninstall = installDecisionInputGuard();
    onYes.mockClear();
    onKey.mockClear();
    window.addEventListener("keydown", keyListener);
    show(prompt(1));
    render(<button type="button" onClick={onYes}>Yes</button>);
  });
  afterEach(() => {
    window.removeEventListener("keydown", keyListener);
    uninstall();
    cleanup();
  });

  it("drops the second click of a double-click when it lands on the next prompt", () => {
    fireEvent.click(screen.getByRole("button", { name: "Yes" }), { detail: 1 });
    show(prompt(2));
    fireEvent.click(screen.getByRole("button", { name: "Yes" }), { detail: 2 });
    expect(onYes).toHaveBeenCalledTimes(1);
    // A fresh click answers the new prompt.
    fireEvent.click(screen.getByRole("button", { name: "Yes" }), { detail: 1 });
    expect(onYes).toHaveBeenCalledTimes(2);
  });

  it("lets a quick run of clicks within one prompt through (a stepper)", () => {
    const button = screen.getByRole("button", { name: "Yes" });
    fireEvent.click(button, { detail: 1 });
    fireEvent.click(button, { detail: 2 });
    fireEvent.click(button, { detail: 3 });
    expect(onYes).toHaveBeenCalledTimes(3);
  });

  it("drops a held key's repeats once the prompt it went down on is gone", () => {
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.keyDown(window, { key: "Escape", repeat: true });
    expect(onKey).toHaveBeenCalledTimes(2); // same prompt: repeats pass
    show(prompt(2));
    fireEvent.keyDown(window, { key: "Escape", repeat: true });
    expect(onKey).toHaveBeenCalledTimes(2);
    fireEvent.keyUp(window, { key: "Escape" });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onKey).toHaveBeenCalledTimes(3);
  });

  it("cancels a held Enter's repeat on a focused button after the prompt changed", () => {
    const button = screen.getByRole("button", { name: "Yes" });
    button.focus();
    fireEvent.keyDown(button, { key: "Enter" });
    show(prompt(2));
    const repeat = fireEvent.keyDown(button, { key: "Enter", repeat: true });
    expect(repeat).toBe(false); // default (the button's click) prevented
  });

  it("leaves typing alone", () => {
    render(<textarea aria-label="Note" />);
    const box = screen.getByRole("textbox", { name: "Note" });
    fireEvent.keyDown(box, { key: "Enter" });
    show(prompt(2));
    expect(fireEvent.keyDown(box, { key: "Enter", repeat: true })).toBe(true);
  });
});
