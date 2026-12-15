import { afterEach, describe, expect, it, vi } from "vitest";

describe("team table choice", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllEnvs();
    vi.resetModules();
    localStorage.clear();
  });

  // "Use Phase's table" is also the way out of a stuck prompt, so it has to
  // work where storage refuses writes (private mode, a full quota).
  it("switches to Phase's table when storage refuses the choice", async () => {
    vi.doMock("../teamMode", () => ({ isTeamMode: () => true }));
    const { isTeamTableEnabled, setTeamTableChoice } = await import("../teamTable.ts");
    expect(isTeamTableEnabled()).toBe(true);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("quota", "QuotaExceededError");
    });
    setTeamTableChoice("phase");
    expect(isTeamTableEnabled()).toBe(false);
  });
});
