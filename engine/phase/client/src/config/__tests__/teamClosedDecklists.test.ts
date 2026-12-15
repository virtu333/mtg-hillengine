import { describe, expect, it, vi } from "vitest";

import { wantsClosedDecklists } from "../../adapter/aiHandReading";
import { teamClosedDecklists } from "../teamClosedDecklists";

vi.mock("../../services/feedPersistence", () => ({
  getCachedFeed: (id: string) =>
    id === "team-decks"
      ? {
        decks: [
          {
            name: "Mono-Green",
            colors: ["G"],
            main: [{ count: 2, name: "Llanowar Elves" }, { count: 1, name: "Forest" }],
            sideboard: [],
          },
          { name: "Empty", colors: [], main: [], sideboard: [] },
        ],
      }
      : null,
}));

describe("teamClosedDecklists", () => {
  it("lists the team's decks one name per copy", () => {
    expect(teamClosedDecklists()).toEqual([
      { name: "Mono-Green", main: ["Llanowar Elves", "Llanowar Elves", "Forest"] },
    ]);
  });
});

describe("wantsClosedDecklists", () => {
  it("reads the AI label", () => {
    expect(wantsClosedDecklists("Medium+read=standard+lists=closed")).toBe(true);
    expect(wantsClosedDecklists("Medium+read=standard")).toBe(false);
    expect(wantsClosedDecklists("Medium")).toBe(false);
  });
});
