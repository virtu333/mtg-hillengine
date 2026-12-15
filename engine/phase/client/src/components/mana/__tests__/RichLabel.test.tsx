import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { flattenRichLabel, RichLabel } from "../RichLabel";

describe("RichLabel", () => {
  it("keeps a cost and its brackets on one line", () => {
    const { container } = render(<RichLabel text="Ninjutsu — return Enduring Curiosity ({1}{U}{B})" />);
    const run = container.querySelector(".whitespace-nowrap");
    expect(run).not.toBeNull();
    expect(run!.textContent).toContain("(");
    expect(run!.textContent).toContain(")");
    expect(run!.querySelectorAll("[data-shard], img, svg, i, span").length).toBeGreaterThan(0);
    expect(container.textContent!.startsWith("Ninjutsu — return Enduring Curiosity ")).toBe(true);
  });

  it("shows no rules citation", () => {
    const { container } = render(<RichLabel text="Return it to your hand (CR 702.49a)." />);
    expect(container.textContent).toBe("Return it to your hand.");
    expect(flattenRichLabel("Pay {2} (CR 118.3)")).toBe("Pay 2");
  });

  it("leaves an unknown brace group as written", () => {
    const { container } = render(<RichLabel text="Choose {nonsense} now" />);
    expect(container.textContent).toBe("Choose {nonsense} now");
  });
});
