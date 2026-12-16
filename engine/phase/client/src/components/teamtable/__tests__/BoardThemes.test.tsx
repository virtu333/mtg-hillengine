import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { BOARDS } from "../board/boards.ts";
import { useBoardPrefs } from "../board/boardPrefs.ts";
import { useMotionPrefs } from "../motion/prefs.ts";
import { useTableStore } from "../tableStore.ts";
import { TeamTable } from "../TeamTable.tsx";

vi.mock("../../../game/dispatch.ts", () => ({ dispatchAction: vi.fn(() => Promise.resolve()) }));
vi.mock("../../card/CardImage.tsx", () => ({ CardImage: () => null }));

function table() {
  const waitingFor: WaitingFor = { type: "Priority", data: { player: 0 } };
  const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], waiting_for: waitingFor });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
  return render(
    <MemoryRouter initialEntries={["/game/x?mode=online"]}>
      <TeamTable onViewZone={() => {}} onOpenSettings={() => {}} />
    </MemoryRouter>,
  );
}

const root = (c: HTMLElement) => c.querySelector<HTMLElement>(".tt") as HTMLElement;

describe("board themes", () => {
  beforeEach(() => {
    useMultiplayerStore.setState({ activePlayerId: 0 });
    useTableStore.getState().reset();
    useBoardPrefs.setState({ board: "felt", sound: false });
    useMotionPrefs.setState({ level: "full" });
  });
  afterEach(() => cleanup());

  it("picks a board from the game menu, keeps the menu open, and remembers it on this device", () => {
    const { container } = table();
    expect(root(container).dataset.board).toBe("felt");
    expect(container.querySelector(".tt-board")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Game menu" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Board/ }));
    const grid = screen.getByRole("menuitemradio", { name: "Grid" });
    fireEvent.pointerDown(grid);
    fireEvent.click(grid);

    expect(root(container).dataset.board).toBe("grid");
    expect(root(container).style.getPropertyValue("--tt-felt-2")).toBe("#070a14");
    expect(container.querySelector(".tt-board")?.getAttribute("aria-hidden")).toBe("true");
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(screen.getByRole("menuitemradio", { name: "Grid" })).toHaveAttribute("aria-checked", "true");
    expect(JSON.parse(localStorage.getItem("hill-table-board") ?? "{}").state.board).toBe("grid");

    // Back to Felt: the room and every override go away.
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Felt" }));
    expect(root(container).dataset.board).toBe("felt");
    expect(root(container).style.getPropertyValue("--tt-felt-2")).toBe("");
    expect(container.querySelector(".tt-board")).toBeNull();
  });

  it("offers a board sound only on a board that has one", () => {
    table();
    fireEvent.click(screen.getByRole("button", { name: "Game menu" }));
    expect(screen.queryByRole("menuitemcheckbox", { name: /Board sound/ })).toBeNull();
    fireEvent.click(screen.getByRole("menuitem", { name: /Board/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Forest" }));
    const sound = screen.getByRole("menuitemcheckbox", { name: /Board sound/ });
    expect(sound).toHaveAttribute("aria-checked", "false");
    fireEvent.click(sound);
    expect(useBoardPrefs.getState().sound).toBe(true);
  });

  it("keeps the room still unless Motion is Full", () => {
    useBoardPrefs.setState({ board: "night" });
    const { container, rerender } = table();
    const room = () => container.querySelector<HTMLElement>(".tt-board");
    expect(room()?.hasAttribute("data-still")).toBe(false);
    for (const level of ["reduced", "off"] as const) {
      useMotionPrefs.setState({ level });
      rerender(
        <MemoryRouter initialEntries={["/game/x?mode=online"]}>
          <TeamTable onViewZone={() => {}} onOpenSettings={() => {}} />
        </MemoryRouter>,
      );
      expect(room()?.hasAttribute("data-still")).toBe(true);
    }
  });

  it("falls back to Felt for a board this build doesn't have", async () => {
    localStorage.setItem("hill-table-board", JSON.stringify({ state: { board: "castle", sound: true }, version: 1 }));
    await useBoardPrefs.persist.rehydrate();
    expect(useBoardPrefs.getState().board).toBe("felt");
    expect(useBoardPrefs.getState().sound).toBe(true);
  });
});

/* ── Readability on every board ─────────────────────────────────── */

function luminance(hex: string): number {
  const h = hex.replace("#", "");
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16) / 255);
  const lin = (c: number) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}
function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** The `--tt-*` colours the table's stylesheet sets on `.tt`. */
function baseVars(): Record<string, string> {
  const tableCss = readFileSync(resolve(__dirname, "../teamTable.css"), "utf8");
  const vars: Record<string, string> = {};
  const block = [...tableCss.matchAll(/\n\.tt \{([^}]*)\}/g)].map((m) => m[1]).join("\n");
  for (const m of block.matchAll(/(--tt-[\w-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) vars[m[1]] = m[2];
  return vars;
}

/** WCAG: small text 4.5, rings, arrows and pile edges 3. */
const SIGNALS: [string, number][] = [
  ["--tt-text", 4.5],
  ["--tt-muted", 4.5],
  ["--tt-gold", 3],
  ["--tt-blue", 3],
  ["--tt-teal", 3],
  ["--tt-orange", 3],
  ["--tt-violet", 3],
  ["--tt-exile-edge", 3],
  ["--tt-yard-edge", 3],
];

describe("every board keeps the table's signals readable", () => {
  const base = baseVars();
  it("reads the table's own colours", () => {
    expect(base["--tt-gold"]).toMatch(/^#/);
    expect(base["--tt-muted"]).toMatch(/^#/);
    expect(base["--tt-exile-edge"]).toMatch(/^#/);
    expect(base["--tt-yard-edge"]).toMatch(/^#/);
  });
  for (const board of BOARDS) {
    it(board.name, () => {
      const vars = { ...base, ...board.vars };
      const failures: string[] = [];
      for (const [name, need] of SIGNALS) {
        const color = vars[name];
        if (!color) continue;
        for (const ground of board.ground) {
          const ratio = contrast(color, ground);
          if (ratio < need) failures.push(`${name} ${color} on ${ground}: ${ratio.toFixed(2)} < ${need}`);
        }
      }
      expect(failures).toEqual([]);
    });
  }
});
