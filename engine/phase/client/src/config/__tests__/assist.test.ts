import { describe, expect, it } from "vitest";

import { assistFeatures, assistFromQuery, assistQueryValue, currentAssist } from "../assist.ts";

describe("assistance modes", () => {
  it("reads the workspace's ?assist= value, defaulting to practice", () => {
    expect(assistFromQuery("rehearsal")).toBe("Rehearsal");
    expect(assistFromQuery("Review")).toBe("Review");
    expect(assistFromQuery("practice")).toBe("Practice");
    expect(assistFromQuery(null)).toBe("Practice");
    expect(assistFromQuery("open-hands")).toBe("Practice");
    expect(assistQueryValue("Rehearsal")).toBe("rehearsal");
  });

  it("treats a match without a mode as practice", () => {
    expect(currentAssist(undefined)).toBe("Practice");
    expect(currentAssist({})).toBe("Practice");
    expect(currentAssist({ assist: "Review" })).toBe("Review");
  });

  it("gives a rehearsal no takebacks, odds or read panel", () => {
    const r = assistFeatures("Rehearsal");
    expect(r).toEqual({
      takebacks: false, knownCards: false, opponentHistory: false, drawOdds: false,
      readPanel: false, readCheckAfterMatch: false, branching: false, fullInfoAfterMatch: false,
    });
    // A player may keep their own notes, as at a paper event: memory aids only.
    const notes = assistFeatures("Rehearsal", true);
    expect(notes.knownCards && notes.opponentHistory).toBe(true);
    expect(notes.drawOdds || notes.readPanel || notes.takebacks).toBe(false);
  });

  it("adds branching and the after-match look only in review", () => {
    const practice = assistFeatures("Practice");
    const review = assistFeatures("Review");
    expect(practice.knownCards && practice.drawOdds && practice.readPanel && practice.takebacks).toBe(true);
    // The read panel's after-match check against her real hands comes with the panel.
    expect(practice.readCheckAfterMatch && review.readCheckAfterMatch).toBe(true);
    expect(practice.branching || practice.fullInfoAfterMatch).toBe(false);
    expect(review.branching && review.fullInfoAfterMatch).toBe(true);
  });
});
