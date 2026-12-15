import { describe, expect, it } from "vitest";

import { withoutRulesCitations } from "../rulesCitations";

describe("withoutRulesCitations", () => {
  it.each([
    ["Monarch steal (CR 725.2)", "Monarch steal"],
    ["Return it to your hand (CR 702.49a).", "Return it to your hand."],
    ["CR 702.83a: Exalted — +1/+1 until end of turn", "Exalted — +1/+1 until end of turn"],
    [
      "CR 702.175a + CR 702.175b: When this permanent enters, create a token.",
      "When this permanent enters, create a token.",
    ],
    ["X can't attack alone (CR 506.5)", "X can't attack alone"],
    ["Dies triggers see it (CR 111.7 note: they do).", "Dies triggers see it."],
  ])("%s", (text, shown) => {
    expect(withoutRulesCitations(text)).toBe(shown);
  });

  it("leaves card text alone", () => {
    const text = "Flying (This creature can't be blocked except by creatures with flying or reach.)";
    expect(withoutRulesCitations(text)).toBe(text);
  });
});
