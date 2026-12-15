import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import type { GameObject, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { BattlefieldSide } from "../Battlefield.tsx";
import { Plate } from "../Plates.tsx";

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
  afterEach(() => {
    cleanup();
    useGameStore.setState({ gameState: null, waitingFor: null });
  });

  // New-teammate review S2: a hovered permanent (z-index 40) drew over the
  // library search prompt (34), kept its hover there and took the clicks
  // meant for the card being searched for.
  it("keeps a hovered permanent under prompts", () => {
    const scrim = zIndexOf(".tt-scrim");
    expect(zIndexOf(".tt-row > .tt-card:hover")).toBeLessThan(scrim);
    expect(zIndexOf(".tt-row > .tt-host:hover")).toBeLessThan(scrim);
  });

  // The same bug from the other side: a crowded row stacks its cards left
  // over right with inline z-indexes, which grew with the number of cards and
  // passed the scrim on a big board.
  it("keeps every card of a very crowded row under the hovered card, the preview and prompts", () => {
    const creatures: GameObject[] = Array.from({ length: 40 }, (_, i) =>
      buildGameObject({
        id: i + 1,
        card_id: i + 1,
        name: `Creature ${i + 1}`,
        zone: "Battlefield",
        controller: 0,
        owner: 0,
        card_types: { supertypes: [], core_types: ["Creature"], subtypes: [] },
      }) as GameObject);
    const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;
    useGameStore.setState({
      gameMode: "online",
      gameState: buildGameState({
        players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
        waiting_for: priority,
        objects: Object.fromEntries(creatures.map((o) => [o.id, o])),
        battlefield: creatures.map((o) => o.id),
      }),
      waitingFor: priority,
      legalActions: [],
    });
    const { container } = render(<BattlefieldSide playerId={0} near stageWidth={1600} sideInset={200} />);
    const layers = [...container.querySelectorAll<HTMLElement>(".tt-crowd > *")].map((el) => Number(el.style.zIndex || 0));
    expect(layers.length).toBe(40);
    expect(Math.max(...layers)).toBeLessThan(zIndexOf(".tt-row > .tt-card:hover"));
    expect(Math.max(...layers)).toBeLessThan(zIndexOf(".tt-peek"));
  });

  // S9: the hand row spans the table's width and sat over your library,
  // graveyard and life plate, so clicks on them did nothing.
  it("lets clicks through the hand row except on its cards", () => {
    expect(rulesFor(".tt-hand").some((d) => d["pointer-events"] === "none")).toBe(true);
    expect(rulesFor(".tt-hand > *").some((d) => d["pointer-events"] === "auto")).toBe(true);
  });

  // Launch check on PR 140: the card highlight ring's class also matched the
  // life plate's priority ring, so the plate of the player the table waits on
  // became a square box laid over the start of their name.
  it("keeps the life plate of the player with priority round and beside the name", () => {
    const sheet = document.createElement("style");
    sheet.textContent = css;
    document.head.append(sheet);
    try {
      render(<Plate playerId={1} name="claude-test-2" sub="" top={0} near={false} hasPriority />);
      const life = document.querySelector<HTMLElement>(".tt-life")!;
      expect(life.classList.contains("tt-ring")).toBe(true);
      const style = getComputedStyle(life);
      expect(style.position).not.toBe("absolute");
      expect(style.borderRadius).toBe("50%");
    } finally {
      sheet.remove();
    }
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
