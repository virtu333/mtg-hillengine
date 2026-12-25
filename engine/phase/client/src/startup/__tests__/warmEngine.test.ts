import { afterEach, beforeEach, expect, it, vi } from "vitest";

const io = vi.hoisted(() => ({ cards: vi.fn(), pictures: vi.fn() }));
vi.mock("../../adapter/wasm-adapter", () => ({ getSharedAdapter: () => ({ warmCardDatabase: io.cards }) }));
vi.mock("../../services/scryfall", () => ({ loadScryfallData: io.pictures }));

import { warmEngineForTeamStart } from "../warmEngine";

const saved = window.__PHASE_CONFIG__;
beforeEach(() => {
  io.cards.mockReset().mockResolvedValue(1);
  io.pictures.mockReset().mockResolvedValue({});
  window.__PHASE_CONFIG__ = { teamMode: "1" };
});
afterEach(() => { window.__PHASE_CONFIG__ = saved; });

it("loads nothing early away from the team start page", async () => {
  await warmEngineForTeamStart("/");
  window.__PHASE_CONFIG__ = {};
  await warmEngineForTeamStart("/start");
  expect(io.cards).not.toHaveBeenCalled();
});

it("leaves a failed load to the page that needs it", async () => {
  io.cards.mockRejectedValue(new Error("offline"));
  io.pictures.mockRejectedValue(new Error("offline"));
  await expect(warmEngineForTeamStart("/start")).resolves.toBeUndefined();
  expect(io.cards).toHaveBeenCalledOnce();
  expect(io.pictures).toHaveBeenCalledOnce();
});
