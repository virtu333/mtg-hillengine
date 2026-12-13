import { describe, expect, it } from "vitest";

import { agreeWithYou } from "../../../viewmodel/agreeWithYou.ts";

describe("agreeWithYou", () => {
  it.each([
    [" loses ", " lose "],
    [" plays ", " play "],
    [" casts ", " cast "],
    [" scries ", " scry "],
    [" sacrifices ", " sacrifice "],
    [" searches ", " search "],
    [" is dealt ", " are dealt "],
    [" has ", " have "],
    [" wins the roll and chooses who takes the first turn", " win the roll and chooses who takes the first turn"],
  ])("%j -> %j", (input, expected) => {
    expect(agreeWithYou(input)).toBe(expected);
  });

  it.each([" tapped", " phased out", " counters removed from ", " — ", " passes"])(
    "leaves %j alone unless it is a verb to change",
    (input) => {
      const out = agreeWithYou(input);
      if (input === " passes") expect(out).toBe(" pass");
      else expect(out).toBe(input);
    },
  );
});
