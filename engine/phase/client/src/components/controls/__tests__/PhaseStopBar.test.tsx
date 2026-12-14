import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useGameStore } from "../../../stores/gameStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { buildGameState } from "../../../test/factories/gameStateFactory.ts";
import {
  CombatPhaseIndicator,
  PhaseIndicatorLeft,
  PhaseIndicatorRight,
  PhaseStopEditor,
  PhaseTick,
} from "../PhaseStopBar.tsx";

describe("PhaseStopBar", () => {
  beforeEach(() => {
    useGameStore.setState({ gameState: buildGameState() });
    usePreferencesStore.setState({ phaseStops: [], animationSpeedMultiplier: 1 });
  });

  afterEach(() => {
    cleanup();
  });

  it("toggles the stop for the side whose turn it is, keeping the other side's", () => {
    render(<PhaseIndicatorLeft />);

    const mainPhase = screen.getByRole("button", {
      name: /Phase stop: First main phase\./,
    });

    expect(mainPhase).not.toHaveAttribute("title");
    expect(mainPhase).toHaveAttribute("aria-label", expect.stringContaining("Play lands and cast spells before combat."));
    expect(mainPhase).toHaveAttribute("aria-label", expect.stringContaining("Passes on your turns. Click to stop here."));
    expect(mainPhase).toHaveAttribute("aria-label", expect.stringContaining("Current phase."));
    expect(mainPhase).toHaveAttribute("aria-pressed", "false");

    // Your turn: the tile sets your-turn stops.
    fireEvent.click(mainPhase);
    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "PreCombatMain", scope: "OwnTurn" },
    ]);
    expect(mainPhase).toHaveAttribute("aria-pressed", "true");
    expect(mainPhase).toHaveAttribute("aria-label", expect.stringContaining("Stops on your turns."));

    // An opponents'-turn stop set elsewhere stays when your side is cleared.
    act(() => {
      usePreferencesStore.setState({ phaseStops: [{ phase: "PreCombatMain", scope: "AllTurns" }] });
    });
    fireEvent.click(mainPhase);
    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "PreCombatMain", scope: "OpponentsTurns" },
    ]);
    expect(mainPhase).toHaveAttribute("aria-pressed", "false");
  });

  it("sets each side on its own in the two-row editor", () => {
    render(<PhaseStopEditor />);
    const upkeeps = screen.getAllByRole("button", { name: /Phase stop: Upkeep step\./ });
    expect(upkeeps).toHaveLength(2);
    const [mine, theirs] = upkeeps;
    expect(theirs).toHaveAttribute("aria-label", expect.stringContaining("Passes on opponents' turns."));

    // Only the opponent's upkeep: the case a single set of stops can't express.
    fireEvent.click(theirs);
    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "Upkeep", scope: "OpponentsTurns" },
    ]);
    expect(mine).toHaveAttribute("aria-pressed", "false");

    fireEvent.click(mine);
    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "Upkeep", scope: "AllTurns" },
    ]);

    fireEvent.click(theirs);
    fireEvent.click(mine);
    expect(usePreferencesStore.getState().phaseStops).toEqual([]);
  });

  it("toggles a stop in place, preserving array order", () => {
    // Order matters: `useGameplayPreferencesSync` dedupes by positional comparison, so
    // a toggle must not move the touched stop to the end of the array.
    usePreferencesStore.setState({
      phaseStops: [
        { phase: "Upkeep", scope: "AllTurns" },
        { phase: "PreCombatMain", scope: "AllTurns" },
      ],
    });
    render(<PhaseIndicatorLeft />);

    fireEvent.click(screen.getByRole("button", { name: /Phase stop: Upkeep step\./ }));

    expect(usePreferencesStore.getState().phaseStops).toEqual([
      { phase: "Upkeep", scope: "OpponentsTurns" },
      { phase: "PreCombatMain", scope: "AllTurns" },
    ]);
  });

  it("describes combat phase group stops", () => {
    render(<CombatPhaseIndicator />);

    expect(
      screen.getByRole("button", {
        name: /Phase stop: Declare attackers step\. The attacking player chooses attackers\./,
      }),
    ).toBeInTheDocument();
  });

  it("gives the editor's tiles tap areas that never overlap a neighbour's", () => {
    // A tap 3px inside Declare attackers once set the Declare blockers stop on a
    // touch tablet: the 9px-per-side tap areas sat 4px apart. Each tap area may
    // reach at most halfway into the gap beside it, and the current tile keeps
    // its width so the gaps don't shift.
    useGameStore.setState({ gameState: buildGameState({ phase: "DeclareAttackers" }) });
    render(<PhaseStopEditor />);
    const tiles = screen.getAllByRole("button", { name: /^Phase stop:/ });
    expect(tiles).toHaveLength(22);
    for (const tile of tiles) {
      expect(tile).toHaveClass("w-7", "before:-inset-x-[2px]", "touch-tablet:before:-inset-x-[6px]");
      expect(tile.className).not.toMatch(/(^|\s)(touch-tablet:)?before:-inset-\[/);
      expect(tile.textContent).toBe("");
    }
    for (const row of new Set(tiles.map((tile) => tile.parentElement!))) {
      expect(row).toHaveClass("gap-1", "touch-tablet:gap-[12px]");
    }
  });

  it("names only the current step and widens only its tile", () => {
    // Layout B: the current tile carries its short step name; every other tile
    // keeps the 32px box. `data-phase-current` is still the single marker the
    // amber phase tick follows.
    useGameStore.setState({ gameState: buildGameState({ phase: "DeclareAttackers" }) });

    render(
      <>
        <PhaseIndicatorLeft />
        <CombatPhaseIndicator />
      </>,
    );

    const current = screen.getByRole("button", { name: /Phase stop: Declare attackers step\./ });
    expect(current).toHaveAttribute("data-phase-current", "true");
    expect(current).toHaveTextContent("Attackers");
    expect(current).toHaveClass("lg:w-auto", "lg:min-w-8", "lg:px-2");

    const idle = screen.getByRole("button", { name: /Phase stop: Beginning of combat step\./ });
    expect(idle).not.toHaveAttribute("data-phase-current");
    expect(idle.textContent).toBe("");
    expect(idle).toHaveClass("lg:w-8");
  });

  it("fills the steps the engine reported, dims later ones and never dims a stopped one", () => {
    useGameStore.setState({
      gameState: buildGameState({
        phase: "DeclareAttackers",
        // The engine's own record: which steps began this turn. Position alone
        // is not evidence: only a step the tally counts is filled.
        steps_started_this_turn: {
          Upkeep: 1,
          Draw: 1,
          PreCombatMain: 1,
          BeginCombat: 1,
          DeclareAttackers: 1,
        },
      }),
    });
    usePreferencesStore.setState({
      // A later step with a stop must stay legible even though it has not
      // happened yet. The phase reading applies to every tile group.
      phaseStops: [{ phase: "EndCombat", scope: "OwnTurn" }],
    });

    render(
      <>
        <PhaseIndicatorLeft />
        <CombatPhaseIndicator />
      </>,
    );

    const upkeep = screen.getByRole("button", { name: /Phase stop: Upkeep step\./ });
    expect(upkeep).toHaveAttribute("data-phase-done", "true");
    expect(upkeep.querySelector("[data-phase-done-underline]")).not.toBeNull();

    const draw = screen.getByRole("button", { name: /Phase stop: Draw step\./ });
    expect(draw).toHaveAttribute("data-phase-done", "true");

    const attackers = screen.getByRole("button", { name: /Phase stop: Declare attackers step\./ });
    expect(attackers).toHaveAttribute("data-phase-current", "true");
    expect(attackers).not.toHaveAttribute("data-phase-done");

    const blockers = screen.getByRole("button", { name: /Phase stop: Declare blockers step\./ });
    expect(blockers).toHaveAttribute("data-phase-dimmed", "true");
    expect(blockers).toHaveClass("opacity-55");

    const endCombat = screen.getByRole("button", { name: /Phase stop: End of combat step\./ });
    expect(endCombat).not.toHaveAttribute("data-phase-dimmed");
    expect(endCombat).not.toHaveClass("opacity-55");
  });

  it("never fills a step the engine skipped", () => {
    useGameStore.setState({
      // CR 508.8: no attackers, so declare blockers and combat damage never
      // began and are absent from the engine's tally. The current step is
      // postcombat main.
      gameState: buildGameState({
        phase: "PostCombatMain",
        steps_started_this_turn: {
          Upkeep: 1,
          Draw: 1,
          PreCombatMain: 1,
          BeginCombat: 1,
          PostCombatMain: 1,
        },
      }),
    });

    render(
      <>
        <CombatPhaseIndicator />
        <PhaseIndicatorRight />
      </>,
    );

    for (const name of [
      /Phase stop: Declare blockers step\./,
      /Phase stop: Combat damage step\./,
    ]) {
      const skipped = screen.getByRole("button", { name });
      expect(skipped).not.toHaveAttribute("data-phase-done");
      expect(skipped.querySelector("[data-phase-done-underline]")).toBeNull();
      // It is behind the current step but was never reported: neither filled
      // nor dimmed as "later".
      expect(skipped).not.toHaveAttribute("data-phase-dimmed");
    }

    const postCombat = screen.getByRole("button", { name: /Phase stop: Second main phase\./ });
    expect(postCombat).toHaveAttribute("data-phase-current", "true");
  });

  it("keeps a step filled when an extra combat moves the turn back over it", () => {
    useGameStore.setState({
      // An added combat (CR 500.8) after the second main: begin-combat has now
      // begun twice, and the second main phase already happened, so it stays
      // filled although the turn has moved back before it.
      gameState: buildGameState({
        phase: "BeginCombat",
        steps_started_this_turn: {
          Upkeep: 1,
          Draw: 1,
          PreCombatMain: 1,
          BeginCombat: 2,
          DeclareAttackers: 1,
          DeclareBlockers: 1,
          CombatDamage: 1,
          EndCombat: 1,
          PostCombatMain: 1,
        },
      }),
    });

    render(
      <>
        <PhaseIndicatorRight />
        <CombatPhaseIndicator />
      </>,
    );

    const secondMain = screen.getByRole("button", { name: /Phase stop: Second main phase\./ });
    expect(secondMain).toHaveAttribute("data-phase-done", "true");
    expect(secondMain).not.toHaveAttribute("data-phase-dimmed");

    // The first combat's steps each began once, so they all read done even
    // though the turn is back at its beginning.
    for (const name of [
      /Phase stop: Declare attackers step\./,
      /Phase stop: Declare blockers step\./,
      /Phase stop: Combat damage step\./,
      /Phase stop: End of combat step\./,
    ]) {
      const combatStep = screen.getByRole("button", { name });
      expect(combatStep).toHaveAttribute("data-phase-done", "true");
      expect(combatStep).not.toHaveAttribute("data-phase-dimmed");
    }

    const beginCombat = screen.getByRole("button", { name: /Phase stop: Beginning of combat step\./ });
    expect(beginCombat).toHaveAttribute("data-phase-current", "true");
    expect(beginCombat).not.toHaveAttribute("data-phase-done");

    const end = screen.getByRole("button", { name: /Phase stop: End step\./ });
    expect(end).not.toHaveAttribute("data-phase-done");
    expect(end).toHaveAttribute("data-phase-dimmed", "true");
  });

  it("fills the steps a resumed mid-turn board already passed", () => {
    // The board attached during declare blockers: the engine's own record
    // carries every step this turn already began, so the passed tiles read
    // done without this client having watched them.
    useGameStore.setState({
      gameState: buildGameState({
        phase: "DeclareBlockers",
        steps_started_this_turn: {
          Untap: 1,
          Upkeep: 1,
          Draw: 1,
          PreCombatMain: 1,
          BeginCombat: 1,
          DeclareAttackers: 1,
          DeclareBlockers: 1,
        },
      }),
    });

    render(
      <>
        <PhaseIndicatorLeft />
        <CombatPhaseIndicator />
      </>,
    );

    for (const name of [
      /Phase stop: Upkeep step\./,
      /Phase stop: Draw step\./,
      /Phase stop: First main phase\./,
      /Phase stop: Declare attackers step\./,
    ]) {
      expect(screen.getByRole("button", { name })).toHaveAttribute(
        "data-phase-done",
        "true",
      );
    }

    const blockers = screen.getByRole("button", { name: /Phase stop: Declare blockers step\./ });
    expect(blockers).toHaveAttribute("data-phase-current", "true");
    expect(blockers).not.toHaveAttribute("data-phase-done");

    const damage = screen.getByRole("button", { name: /Phase stop: Combat damage step\./ });
    expect(damage).not.toHaveAttribute("data-phase-done");
    expect(damage).toHaveAttribute("data-phase-dimmed", "true");
  });

  it("starts a new turn with no fills from the previous turn's tally", () => {
    useGameStore.setState({
      gameState: buildGameState({
        phase: "PreCombatMain",
        steps_started_this_turn: { Upkeep: 1, Draw: 1, PreCombatMain: 1 },
      }),
    });

    render(<PhaseIndicatorLeft />);

    const main = screen.getByRole("button", { name: /Phase stop: First main phase\./ });
    expect(main).toHaveAttribute("data-phase-current", "true");

    act(() => {
      useGameStore.setState({
        // The engine cleared its tally when the next turn began (CR 500.1);
        // only the new turn's upkeep has begun so far.
        gameState: buildGameState({
          turn_number: 2,
          phase: "Upkeep",
          steps_started_this_turn: { Upkeep: 1 },
        }),
      });
    });

    expect(
      screen.getByRole("button", { name: /Phase stop: First main phase\./ }),
    ).not.toHaveAttribute("data-phase-done");
    expect(
      screen.getByRole("button", { name: /Phase stop: Draw step\./ }),
    ).not.toHaveAttribute("data-phase-done");
    expect(
      screen.getByRole("button", { name: /Phase stop: Upkeep step\./ }),
    ).toHaveAttribute("data-phase-current", "true");
  });

  it("outlines a stopped tile and marks it with its side's colour", () => {
    usePreferencesStore.setState({
      phaseStops: [{ phase: "Draw", scope: "OwnTurn" }],
    });

    render(<PhaseIndicatorLeft />);

    const draw = screen.getByRole("button", { name: /Phase stop: Draw step\./ });
    expect(draw).toHaveClass("border-emerald-400");

    const bar = draw.querySelector("[data-phase-stop-bar]");
    expect(bar).not.toBeNull();
    expect(bar).toHaveClass("bg-emerald-400");
    expect(bar).toHaveClass("h-1");
    // The old 4px dot is gone: the stop is the outline plus this bar.
    expect(draw.querySelector(".rounded-full")).toBeNull();
  });

  it("flashes the tile that just became current, and not at animation speed 0", () => {
    useGameStore.setState({ gameState: buildGameState({ phase: "Upkeep" }) });
    render(<PhaseIndicatorLeft />);

    const draw = screen.getByRole("button", { name: /Phase stop: Draw step\./ });
    expect(draw).not.toHaveClass("phase-tile-flash");

    act(() => {
      useGameStore.setState({ gameState: buildGameState({ phase: "Draw" }) });
    });
    expect(draw).toHaveClass("phase-tile-flash");

    act(() => {
      usePreferencesStore.setState({ animationSpeedMultiplier: 0 });
    });
    const main = screen.getByRole("button", { name: /Phase stop: First main phase\./ });
    act(() => {
      useGameStore.setState({ gameState: buildGameState({ phase: "PreCombatMain" }) });
    });
    expect(main).toHaveAttribute("data-phase-current", "true");
    expect(main).not.toHaveClass("phase-tile-flash");
  });

  it("keeps Enter and Space on a phase tile away from the table's shortcuts", () => {
    const outer = vi.fn();
    render(
      <div onKeyDown={outer}>
        <PhaseIndicatorLeft />
      </div>,
    );
    const tile = screen.getByRole("button", { name: /Phase stop: First main phase\./ });
    fireEvent.keyDown(tile, { key: "Enter" });
    fireEvent.keyDown(tile, { key: " " });
    expect(outer).not.toHaveBeenCalled();
    fireEvent.keyDown(tile, { key: "Escape" });
    expect(outer).toHaveBeenCalledTimes(1);
  });
});

describe("PhaseTick", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("stays where the player sees the phase while the seat is measured at another size", () => {
    useGameStore.setState({ gameState: buildGameState() });
    usePreferencesStore.setState({ animationSpeedMultiplier: 1 });
    const { container } = render(
      <div data-testid="seat"><div data-phase-current="true" data-rect="100,50,40,30" /><PhaseTick /></div>,
    );
    const tile = container.querySelector<HTMLElement>("[data-phase-current]")!;
    let rect = new DOMRect(100, 50, 40, 30);
    vi.spyOn(tile, "getBoundingClientRect").mockImplementation(() => rect);
    vi.useFakeTimers();
    act(() => {
      window.dispatchEvent(new Event("resize"));
    });
    const tick = () => container.querySelector<HTMLElement>(".phase-tick");
    expect(tick()?.style.left).toBe("120px");
    expect(tick()?.style.top).toBe("45px");
    // The seat is laid out at a trial zoom behind its copy: the live tile moves, the picture does not.
    container.firstElementChild!.setAttribute("data-seat-held", "");
    rect = new DOMRect(300, 200, 20, 15);
    act(() => {
      window.dispatchEvent(new Event("resize"));
      vi.advanceTimersByTime(600);
    });
    expect(tick()?.style.left, "the tick did not follow the hidden tile").toBe("120px");
    expect(tick()?.style.top).toBe("45px");
    container.firstElementChild!.removeAttribute("data-seat-held");
    act(() => {
      window.dispatchEvent(new Event("resize"));
    });
    expect(tick()?.style.left).toBe("310px");
    vi.useRealTimers();
  });
});

