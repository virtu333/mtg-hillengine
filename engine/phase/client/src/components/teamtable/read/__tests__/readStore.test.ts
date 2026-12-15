import { afterEach, describe, expect, it, vi } from "vitest";

import { KEPT_READS, useReadStore } from "../readStore.ts";

const reads = () => Object.keys(localStorage).filter((k) => k.startsWith("phase-team-read:"));

describe("stored hand reads", () => {
  afterEach(() => {
    vi.useRealTimers();
    localStorage.clear();
  });

  // Every match writes its own key; without a cap they fill storage over a
  // season of testing, and then every other saved setting stops saving too.
  it("keeps only the most recent matches, never the one in use", () => {
    vi.useFakeTimers();
    for (let match = 0; match < KEPT_READS + 10; match++) {
      vi.setSystemTime(1_000_000 + match * 1000);
      useReadStore.getState().load(`match-${match}:0`, 1);
    }
    expect(reads()).toHaveLength(KEPT_READS);
    expect(localStorage.getItem(`phase-team-read:match-${KEPT_READS + 9}:0`)).not.toBeNull();
    expect(localStorage.getItem("phase-team-read:match-0:0")).toBeNull();
  });

  it("keeps reads saved before reads had a time once, then ages them out behind newer ones", () => {
    vi.useFakeTimers();
    vi.setSystemTime(5_000_000);
    for (let match = 0; match < KEPT_READS + 5; match++) {
      localStorage.setItem(`phase-team-read:old-${match}`, JSON.stringify({ open: false, game: 1, games: {} }));
    }
    useReadStore.getState().load("new-0:0", 1);
    expect(reads()).toHaveLength(KEPT_READS + 6);

    for (let match = 1; match < KEPT_READS + 1; match++) {
      vi.setSystemTime(5_000_000 + match * 1000);
      useReadStore.getState().load(`new-${match}:0`, 1);
    }
    expect(reads()).toHaveLength(KEPT_READS);
    expect(reads().every((k) => k.startsWith("phase-team-read:new-"))).toBe(true);
  });

  it("still drops old reads when storage is too full to date an undated one", () => {
    vi.useFakeTimers();
    for (let match = 0; match < KEPT_READS + 5; match++) {
      vi.setSystemTime(1_000_000 + match * 1000);
      useReadStore.getState().load(`match-${match}:0`, 1);
    }
    localStorage.setItem("phase-team-read:undated", JSON.stringify({ open: false, game: 1, games: {} }));
    const setItem = localStorage.setItem.bind(localStorage);
    const full = vi.spyOn(localStorage, "setItem").mockImplementation((key: string, value: string) => {
      if (key === "phase-team-read:undated") throw new DOMException("full", "QuotaExceededError");
      setItem(key, value);
    });
    try {
      vi.setSystemTime(2_000_000);
      useReadStore.getState().load("match-new:0", 1);
    } finally {
      full.mockRestore();
    }
    // The oldest dated read left before this load goes; the undated one stays.
    expect(localStorage.getItem("phase-team-read:match-5:0")).toBeNull();
    expect(localStorage.getItem("phase-team-read:undated")).not.toBeNull();
    expect(reads()).toHaveLength(KEPT_READS + 1);
  });
});
