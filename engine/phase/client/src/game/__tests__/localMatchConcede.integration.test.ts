import "fake-indexeddb/auto";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { afterAll, afterEach, beforeAll, expect, it, vi } from "vitest";
import init, { clear_game_state, export_game_state_json, initialize_game, submit_action } from "@wasm/engine";
import { WasmAdapter } from "../../adapter/wasm-adapter";
import type { GameAction, TrustedGameStateEnvelope } from "../../adapter/types";
import { useGameStore } from "../../stores/gameStore";
import { usePreferencesStore } from "../../stores/preferencesStore";
import { readIntegrationCards } from "../../test/helpers/integrationCards";
import { abandonPendingDispatches, dispatchActionWithOutcome, dispatchLocalMatchConcede } from "../dispatch";

// mtg-hillengine fork. Launch check 2026-12-15: "Concede entire match" in a
// bot best-of-three went to the home page. A real engine behind the local
// path records the match forfeit, as the server does online.
const keep: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
let adapter: WasmAdapter;
let inGame: TrustedGameStateEnvelope;

beforeAll(async () => {
  const bytes = await readFile(resolve(__dirname, "../../wasm/engine_wasm_bg.wasm"));
  await init({ module_or_path: await WebAssembly.compile(bytes) });
  const faces = await readIntegrationCards();
  const cards = JSON.stringify({ forest: faces["forest"], island: faces["island"] });
  vi.stubGlobal("Worker", undefined);
  vi.stubGlobal("fetch", async () => new Response(cards));
  adapter = new WasmAdapter();
  await adapter.initialize();
  await adapter.warmCardDatabase();
  const deck = { main_deck: Array<string>(60).fill("Forest"), sideboard: ["Island"], commander: [] };
  initialize_game({ player: deck, opponent: deck, ai_decks: [] }, 7, null, { match_type: "Bo3" }, 2, 0);
  for (const actor of [0, 1]) {
    const outcome = submit_action(actor, keep);
    if (outcome.status !== "applied") throw new Error(JSON.stringify(outcome));
  }
  inGame = JSON.parse(export_game_state_json()) as TrustedGameStateEnvelope;
}, 120_000);

afterEach(() => {
  abandonPendingDispatches();
  vi.restoreAllMocks();
  useGameStore.setState({ adapter: null });
  useGameStore.getState().reset();
  clear_game_state();
});

afterAll(() => {
  adapter?.dispose();
  vi.unstubAllGlobals();
});

async function seed(gameId: string): Promise<void> {
  usePreferencesStore.setState({ animationSpeedMultiplier: 0 });
  useGameStore.setState({ gameMode: "ai" });
  await expect(useGameStore.getState().resumeGame(gameId, adapter, inGame)).resolves.toBe("installed");
  expect(useGameStore.getState().gameState?.match_phase ?? "InGame").toBe("InGame");
}

function expectConcededMatch(betweenGames: boolean): void {
  const { gameState, waitingFor } = useGameStore.getState();
  expect(waitingFor).toEqual({ type: "GameOver", data: { winner: 1 } });
  expect(gameState?.match_phase).toBe("Completed");
  expect(gameState?.match_forfeit_result).toMatchObject({ winner: 1, forfeiting_player: 0, cause: "MatchConcede" });
  // Serialized only when true.
  expect(gameState?.match_forfeit_result?.between_games ?? false).toBe(betweenGames);
  expect(gameState?.match_score?.p1_wins).toBe(2);
}

it("ends a bot best-of-three as a conceded match from the middle of a game", async () => {
  await seed("local-match-concede-in-game");
  await dispatchLocalMatchConcede(0);
  expectConcededMatch(false);
});

it("ends it from sideboarding too, after a conceded game", async () => {
  await seed("local-match-concede-between-games");
  await expect(dispatchActionWithOutcome({ type: "Concede", data: { player_id: 0 } }, 0))
    .resolves.toEqual({ status: "applied" });
  expect(useGameStore.getState().gameState?.match_phase).toBe("BetweenGames");
  await dispatchLocalMatchConcede(0);
  expectConcededMatch(true);
});

/** Send `first`, and hold the engine's answer to it until `release` is called. */
async function holdFirst(first: GameAction, actor: number) {
  const submit = adapter.mutateLocal.bind(adapter);
  let reached!: () => void;
  let release!: () => void;
  const atEngine = new Promise<void>((done) => { reached = done; });
  const released = new Promise<void>((done) => { release = done; });
  vi.spyOn(adapter, "mutateLocal").mockImplementationOnce(async (request, admit) => {
    const result = await submit(request, admit);
    reached();
    await released;
    return result;
  });
  const outcome = dispatchActionWithOutcome(first, actor);
  await atEngine;
  return { outcome, release };
}

// CI flake 2026-12-24 (bot-start.spec.ts): "Concede this game" pressed while the
// bot was still answering Keep closed its dialog and the game went on.
it("concedes a game when the press waited behind another action that moved the prompt on", async () => {
  await seed("game-concede-queued");
  const { outcome, release } = await holdFirst({ type: "PassPriority" }, 0);
  const conceded = dispatchActionWithOutcome({ type: "Concede", data: { player_id: 0 } }, 0);
  release();
  await expect(outcome).resolves.toEqual({ status: "applied" });
  await expect(conceded).resolves.toEqual({ status: "applied" });
  const { gameState } = useGameStore.getState();
  expect(gameState?.match_phase).toBe("BetweenGames");
  expect(gameState?.match_score).toMatchObject({ p0_wins: 0, p1_wins: 1 });
});

it("doesn't concede anything more when the game ended while the press waited", async () => {
  await seed("game-concede-queued-past-the-end");
  const { outcome, release } = await holdFirst({ type: "Concede", data: { player_id: 1 } }, 1);
  const late = dispatchActionWithOutcome({ type: "Concede", data: { player_id: 0 } }, 0);
  release();
  await expect(outcome).resolves.toEqual({ status: "applied" });
  await expect(late).resolves.toEqual({ status: "superseded", cause: "queue-dropped" });
  const { gameState } = useGameStore.getState();
  expect(gameState?.match_phase).toBe("BetweenGames");
  expect(gameState?.match_score).toMatchObject({ p0_wins: 1, p1_wins: 0 });
});

// Review of the fix above: the engine already names the next game while the
// seats board, so the game number alone let this press lose game 2 and the match.
it("doesn't concede the next game when the press waited from between games", async () => {
  await seed("game-concede-queued-between-games");
  const act = async (action: GameAction, actor: number) =>
    expect(await dispatchActionWithOutcome(action, actor)).toEqual({ status: "applied" });
  await act({ type: "Concede", data: { player_id: 0 } }, 0);
  const between = useGameStore.getState().gameState;
  expect(between?.match_phase).toBe("BetweenGames");
  const boarded: GameAction = {
    type: "SubmitSideboard",
    data: { main: [{ name: "Forest", count: 60 }], sideboard: [{ name: "Island", count: 1 }] },
  };
  await act(boarded, 0);
  await act(boarded, 1);
  expect(useGameStore.getState().waitingFor?.type).toBe("BetweenGamesChoosePlayDraw");
  const { outcome, release } = await holdFirst({ type: "ChoosePlayDraw", data: { play_first: true } }, 0);
  const late = dispatchActionWithOutcome({ type: "Concede", data: { player_id: 0 } }, 0);
  release();
  await expect(outcome).resolves.toEqual({ status: "applied" });
  await expect(late).resolves.toEqual({ status: "superseded", cause: "queue-dropped" });
  const { gameState } = useGameStore.getState();
  expect(gameState?.match_phase).toBe("InGame");
  expect(gameState?.match_score).toMatchObject({ p0_wins: 0, p1_wins: 1 });
});
