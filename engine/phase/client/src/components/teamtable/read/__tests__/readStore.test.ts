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
});
