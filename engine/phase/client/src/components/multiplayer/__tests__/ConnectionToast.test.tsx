import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { useMultiplayerStore } from "../../../stores/multiplayerStore";
import { ConnectionToast } from "../ConnectionToast";

afterEach(() => {
  cleanup();
  useMultiplayerStore.getState().clearAllToasts();
});

it("offers Retry and Settings only while the message is about the connection", async () => {
  const onRetry = vi.fn();
  render(<ConnectionToast onRetry={onRetry} onSettings={vi.fn()} />);
  const { showToast } = useMultiplayerStore.getState();

  showToast("Takeback request declined.");
  await screen.findByText("Takeback request declined.");
  expect(screen.queryByRole("button")).toBeNull();

  // The same slot, now about a lost connection, and back again.
  showToast("Connection failed.", { connectionProblem: true });
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  expect(onRetry).toHaveBeenCalledTimes(1);

  showToast("Connection failed.", { connectionProblem: true });
  expect(await screen.findByRole("button", { name: "Settings" })).toBeInTheDocument();
  showToast("Ana joined the game.");
  await screen.findByText("Ana joined the game.");
  expect(screen.queryByRole("button")).toBeNull();
});
