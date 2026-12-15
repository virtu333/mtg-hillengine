import { afterEach, describe, expect, it } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { PROMPT_OWNER, promptOwner } from "../../../config/promptOwner.ts";
import { tableOwnsPrompt } from "../../../config/teamTable.ts";
import { watchedPrompt } from "../StuckPrompt.tsx";

function kinds(owner: string): string[] {
  return Object.entries(PROMPT_OWNER)
    .filter(([, o]) => o === owner)
    .map(([k]) => k)
    .sort();
}

const search = (data: Record<string, unknown>) =>
  ({ type: "SearchChoice", data: { player: 0, cards: [], count: 1, ...data } }) as unknown as WaitingFor;

describe("prompt routing table", () => {
  afterEach(() => localStorage.clear());

  // A change to either list is a decision about who draws a prompt: update
  // the table's screens and this test together.
  it("gives the board and the table exactly the prompts they draw", () => {
    expect(kinds("board")).toEqual(["DeclareAttackers", "DeclareBlockers", "Priority"]);
    expect(kinds("table")).toEqual([
      "BetweenGamesSideboard",
      "ChooseStartingPlayer",
      "GameOver",
      "MulliganDecision",
      "OpeningHandBottomCards",
      "ScryChoice",
      "SearchChoice",
      "SurveilChoice",
    ]);
  });

  it("leaves constrained and split searches to Phase", () => {
    expect(promptOwner(search({}))).toBe("table");
    expect(promptOwner(search({ constraint: { type: "None" } }))).toBe("table");
    expect(promptOwner(search({ constraint: { type: "SharedQuality", data: {} } }))).toBe("phase");
    expect(promptOwner(search({ split: { zones: [] } }))).toBe("phase");
  });

  it("keeps Phase's dialog for other prompts and when Phase's table is chosen", () => {
    const scry = { type: "ScryChoice", data: { player: 0, cards: [] } } as unknown as WaitingFor;
    const named = { type: "NamedChoice", data: { player: 0, options: [] } } as unknown as WaitingFor;
    expect(tableOwnsPrompt(named)).toBe(false);
    localStorage.setItem("phase-team-table", "phase");
    expect(tableOwnsPrompt(scry)).toBe(false);
  });

  it("watches every prompt that isn't a board prompt", () => {
    for (const [type, owner] of Object.entries(PROMPT_OWNER)) {
      if (type === "SearchChoice" || type === "GameOver") continue;
      const prompt = { type, data: { player: 0 } } as unknown as WaitingFor;
      expect(watchedPrompt(prompt, true) === null).toBe(owner === "board");
    }
  });
});
