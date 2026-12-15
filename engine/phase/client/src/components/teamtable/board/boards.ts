/**
 * The boards a player can pick for the team table. A board is only the room
 * around the game: the cloth under the cards, a decoration layer behind the
 * stage, and the tint of panels and lines. Cards, rings, arrows, piles and
 * buttons keep the same look and meaning on every board, so nothing a player
 * reads from the table changes with the choice.
 *
 * Signal colours (gold, blue, teal, orange, red, violet exile, ash graveyard)
 * are never used for decoration, and every board keeps them readable: see
 * __tests__/boardContrast.test.ts.
 */

export type BoardId = "felt" | "grid" | "temple" | "night" | "forest";

export interface Board {
  id: BoardId;
  name: string;
  /** A small picture of the board for the picker. */
  swatch: string;
  /** CSS variables set on the table root; they override teamTable.css's `.tt` values. */
  vars: Record<string, string>;
  /**
   * The darkest and the brightest colour the board shows where table pieces
   * sit, decoration included (light shafts, horizon glow). The contrast test
   * checks every signal against both.
   */
  ground: [string, string];
}

/** On every board but Felt: small grey text and the pile edges one step lighter, for the busier rooms. */
const DARK_ROOM = {
  "--tt-muted": "#a3b2a9",
  "--tt-violet": "#9a8fd0",
  "--tt-exile-edge": "#9a8fd0",
  "--tt-yard-edge": "#a39886",
};

export const BOARDS: Board[] = [
  {
    id: "felt",
    name: "Felt",
    swatch: "radial-gradient(ellipse at 50% 45%, #2a3f33, #16211b)",
    vars: {},
    ground: ["#24362c", "#16211b"],
  },
  {
    id: "grid",
    name: "Grid",
    swatch: "linear-gradient(#070a14 0 46%, #ff3dbd88 47%, #0b1028 49%, #070a14)",
    vars: {
      ...DARK_ROOM,
      "--tt-felt-0": "#121634",
      "--tt-felt-1": "#0b0f22",
      "--tt-felt-2": "#070a14",
      "--tt-panel": "#0a0e1c",
      "--tt-panel-2": "#0e1326",
      "--tt-line": "#1f2c4a",
      "--tt-line-2": "#2f4166",
      "--tt-board-scrim": "rgba(7, 10, 20, 0.78)",
    },
    ground: ["#070a14", "#16163a"],
  },
  {
    id: "temple",
    name: "Temple",
    swatch: "linear-gradient(105deg, #1a2226 30%, #3a4746 40%, #1a2226 52%)",
    vars: {
      ...DARK_ROOM,
      "--tt-felt-0": "#25302f",
      "--tt-felt-1": "#1d2629",
      "--tt-felt-2": "#1a2226",
      "--tt-panel": "#121a1c",
      "--tt-panel-2": "#172124",
      "--tt-line": "#2b3b3d",
      "--tt-line-2": "#3d5254",
      "--tt-board-scrim": "rgba(16, 22, 24, 0.78)",
    },
    ground: ["#1a2226", "#34403f"],
  },
  {
    id: "night",
    name: "Night sky",
    swatch: "radial-gradient(circle at 70% 30%, #1a2140, #080c1a 70%)",
    vars: {
      ...DARK_ROOM,
      "--tt-felt-0": "#141c36",
      "--tt-felt-1": "#0d1430",
      "--tt-felt-2": "#080c1a",
      "--tt-panel": "#0b1022",
      "--tt-panel-2": "#10162c",
      "--tt-line": "#232d4f",
      "--tt-line-2": "#34416b",
      "--tt-board-scrim": "rgba(8, 11, 24, 0.76)",
    },
    ground: ["#080c1a", "#1a2140"],
  },
  {
    id: "forest",
    name: "Forest",
    swatch: "radial-gradient(circle at 30% 30%, #3a4f2a, #132013 70%)",
    vars: {
      ...DARK_ROOM,
      "--tt-felt-0": "#1f2d1d",
      "--tt-felt-1": "#152015",
      "--tt-felt-2": "#0e170f",
      "--tt-panel": "#0d150e",
      "--tt-panel-2": "#121c13",
      "--tt-line": "#26381f",
      "--tt-line-2": "#375030",
      "--tt-board-scrim": "rgba(10, 18, 11, 0.78)",
    },
    ground: ["#0e170f", "#2e3f24"],
  },
];

export function boardById(id: string | null | undefined): Board {
  return BOARDS.find((b) => b.id === id) ?? BOARDS[0];
}
