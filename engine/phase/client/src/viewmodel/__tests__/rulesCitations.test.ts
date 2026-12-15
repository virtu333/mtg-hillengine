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
    ["Dies triggers see it (CR 111.7 note: they do).", "Dies triggers see it (they do)."],
    ["Taps it (CR 701.26a: tapped permanents can't attack).", "Taps it (tapped permanents can't attack)."],
    ["Draws (see CR 121.2) a card", "Draws a card"],
    ["Draws two (CR 121.2a-c).", "Draws two."],
    ["Draws two (CR 121.2a–c).", "Draws two."],
    ["Copies its values (CR 613.7b/d)", "Copies its values"],
    ["Checks again (CR 704.5a – state-based actions)", "Checks again (state-based actions)"],
  ])("%s", (text, shown) => {
    expect(withoutRulesCitations(text)).toBe(shown);
  });

  it("keeps the explanation in a parenthetical that only starts with a citation", () => {
    expect(withoutRulesCitations("Can't be countered (CR 101.2, but a replacement still applies)")).toBe(
      "Can't be countered (CR 101.2, but a replacement still applies)",
    );
  });

  it("leaves card text alone", () => {
    const text = "Flying (This creature can't be blocked except by creatures with flying or reach.)";
    expect(withoutRulesCitations(text)).toBe(text);
  });
});
