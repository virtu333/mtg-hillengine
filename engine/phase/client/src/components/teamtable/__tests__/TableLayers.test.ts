import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// jsdom has no layout or hit-testing, so these read the table's stylesheet
// for the stacking and pointer rules that decide which element takes a click.
const css = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../teamTable.css"), "utf8")
  .replace(/\/\*[\s\S]*?\*\//g, "");

/** The declarations of every rule whose selector list contains `selector`. */
function rulesFor(selector: string): Record<string, string>[] {
  const out: Record<string, string>[] = [];
  for (const match of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = match[1].split(",").map((s) => s.trim().replace(/\s+/g, " "));
    if (!selectors.includes(selector)) continue;
    const decls: Record<string, string> = {};
    for (const decl of match[2].split(";")) {
      const i = decl.indexOf(":");
      if (i > 0) decls[decl.slice(0, i).trim()] = decl.slice(i + 1).replace("!important", "").trim();
    }
    out.push(decls);
  }
  return out;
}

function zIndexOf(selector: string): number {
  const values = rulesFor(selector).map((d) => d["z-index"]).filter((v) => v != null);
  expect(values.length, `${selector} sets a z-index`).toBeGreaterThan(0);
  return Number(values[values.length - 1]);
}

describe("team table layers", () => {
  // New-teammate review S2: a hovered permanent (z-index 40) drew over the
  // library search prompt (34), kept its hover there and took the clicks
  // meant for the card being searched for.
  it("keeps a hovered permanent under prompts", () => {
    const scrim = zIndexOf(".tt-scrim");
    expect(zIndexOf(".tt-row > .tt-card:hover")).toBeLessThan(scrim);
    expect(zIndexOf(".tt-row > .tt-host:hover")).toBeLessThan(scrim);
  });

  // S9: the hand row spans the table's width and sat over your library,
  // graveyard and life plate, so clicks on them did nothing.
  it("lets clicks through the hand row except on its cards", () => {
    expect(rulesFor(".tt-hand").some((d) => d["pointer-events"] === "none")).toBe(true);
    expect(rulesFor(".tt-hand > *").some((d) => d["pointer-events"] === "auto")).toBe(true);
  });

  // S10: the cost badge sat at a hand card's top right, raised above the
  // next card, so it covered that card's name.
  it("keeps a hand card's cost badge on its own showing part, under the next card", () => {
    const badge = Object.assign({}, ...rulesFor(".tt-cost")) as Record<string, string>;
    expect(badge.left).toBeDefined();
    expect(badge.right).toBeUndefined();
    expect(badge["z-index"]).toBeUndefined();
  });
});
