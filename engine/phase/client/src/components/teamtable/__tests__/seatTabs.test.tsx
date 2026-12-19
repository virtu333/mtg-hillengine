import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { seatTabKey, useSeatTabs, waitingTabKey } from "../seatTabs.ts";

/** Each hook is one tab; they share this process's BroadcastChannel. */
function tab(page = "game") {
  const retake = vi.fn();
  const hook = renderHook(({ shown }) => useSeatTabs(shown, retake), { initialProps: { shown: page } });
  return {
    retake,
    announce: (seat: string) => act(() => hook.result.current.announce(seat)),
    elsewhere: () => hook.result.current.elsewhere,
    show: (shown: string) => hook.rerender({ shown }),
  };
}
const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
/** Longer than the wait before a tab makes sure of its seat. */
const RETAKE = 500;

describe("one seat, one tab", () => {
  it("the tab that had the seat learns another tab took it; the taker does not", async () => {
    const first = tab();
    first.announce(seatTabKey("GAME1", 1));
    await settle();
    const second = tab();

    second.announce(seatTabKey("game1", 1));
    await waitFor(() => expect(first.elsewhere()).toBe(true));
    await settle(RETAKE);
    expect(second.elsewhere()).toBe(false);
    // The second tab opened long after the first was seated: nothing to make sure of.
    expect(second.retake).not.toHaveBeenCalled();
    expect(first.retake).not.toHaveBeenCalled();
  });

  it("the other seat of the same game in this browser is left alone", async () => {
    const host = tab();
    const guest = tab();
    host.announce(waitingTabKey("GAME2"));
    await settle();
    guest.announce(seatTabKey("GAME2", 1));
    host.announce(seatTabKey("GAME2", 0));
    await settle(RETAKE);
    expect(host.elsewhere()).toBe(false);
    expect(guest.elsewhere()).toBe(false);
    expect(host.retake).not.toHaveBeenCalled();
    expect(guest.retake).not.toHaveBeenCalled();
  });

  it("another game, or a tab that has no seat yet, is left alone", async () => {
    const playing = tab();
    const loading = tab();
    const other = tab();
    playing.announce(seatTabKey("GAME3", 1));
    other.announce(seatTabKey("GAME4", 1));
    await settle();
    expect(playing.elsewhere()).toBe(false);
    expect(loading.elsewhere()).toBe(false);
    expect(other.elsewhere()).toBe(false);
  });

  it("a host waiting for an opponent learns the game was opened in another tab", async () => {
    const first = tab();
    first.announce(waitingTabKey("GAME5"));
    await settle();
    const second = tab();
    second.announce(waitingTabKey("GAME5"));
    await waitFor(() => expect(first.elsewhere()).toBe(true));
    // The game starts in the second tab; it keeps the seat.
    second.announce(seatTabKey("GAME5", 0));
    await settle();
    expect(second.elsewhere()).toBe(false);
  });

  it("two tabs given the seat almost at once: the later one keeps it and makes sure of it", async () => {
    const first = tab();
    const second = tab();
    const clock = vi.spyOn(Date, "now");
    try {
      // Both say so before either hears the other.
      clock.mockReturnValue(1_000);
      first.announce(seatTabKey("GAME6", 0));
      clock.mockReturnValue(1_001);
      second.announce(seatTabKey("GAME6", 0));
    } finally {
      clock.mockRestore();
    }
    await waitFor(() => expect(first.elsewhere()).toBe(true));
    await waitFor(() => expect(second.retake).toHaveBeenCalledTimes(1));
    expect(second.elsewhere()).toBe(false);
    expect(first.retake).not.toHaveBeenCalled();
  });

  it("a tab seated just after it heard another tab take the seat makes sure of it", async () => {
    const reconnecting = tab();
    const loading = tab();
    reconnecting.announce(seatTabKey("GAME7", 1));
    await settle();
    // The loading tab heard that, then is seated itself: the server may have attached them either way round.
    loading.announce(seatTabKey("GAME7", 1));
    await waitFor(() => expect(reconnecting.elsewhere()).toBe(true));
    await waitFor(() => expect(loading.retake).toHaveBeenCalledTimes(1));
    expect(loading.elsewhere()).toBe(false);
    expect(reconnecting.retake).not.toHaveBeenCalled();
  });

  it("of three tabs seated at once, only the last makes sure", async () => {
    const tabs = [tab(), tab(), tab()];
    const clock = vi.spyOn(Date, "now");
    try {
      tabs.forEach((each, index) => {
        clock.mockReturnValue(2_000 + index);
        each.announce(seatTabKey("GAME8", 0));
      });
    } finally {
      clock.mockRestore();
    }
    await waitFor(() => expect(tabs[2].retake).toHaveBeenCalledTimes(1));
    await settle(RETAKE);
    expect(tabs.map((each) => each.elsewhere())).toEqual([true, true, false]);
    expect(tabs[0].retake).not.toHaveBeenCalled();
    expect(tabs[1].retake).not.toHaveBeenCalled();
  });

  it("the holder saying so again after a reconnect changes nothing for it", async () => {
    const first = tab();
    first.announce(seatTabKey("GAME9", 0));
    await settle();
    const second = tab();
    second.announce(seatTabKey("GAME9", 0));
    await waitFor(() => expect(first.elsewhere()).toBe(true));
    second.announce(seatTabKey("GAME9", 0));
    await settle(RETAKE);
    expect(second.elsewhere()).toBe(false);
    expect(second.retake).not.toHaveBeenCalled();
  });

  it("the notice belongs to the game it happened in", async () => {
    const first = tab("game-a");
    first.announce(seatTabKey("GAMEA", 0));
    await settle();
    const second = tab("game-a");
    second.announce(seatTabKey("GAMEA", 0));
    await waitFor(() => expect(first.elsewhere()).toBe(true));
    first.show("game-b");
    expect(first.elsewhere()).toBe(false);
    // And the seat it lost is not held against the new page.
    second.announce(seatTabKey("GAMEA", 0));
    await settle();
    expect(first.elsewhere()).toBe(false);
  });
});
