import "./replay.css";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useParams, useSearchParams } from "react-router";

import type { PlayerId } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { teamWorkspaceUrl } from "../../../stores/teamIdentity.ts";
import { ReplayBoard } from "./ReplayBoard.tsx";
import {
  buildBoards,
  indexOfPlace,
  placeOf,
  stepFrom,
  stepOfOrdinal,
  stopsOf,
  thinkTime,
  turnStop,
  turnsOf,
  withNames,
  type ReplayResponse,
  type ReplayStep,
  type ReplayViewName,
  type StepPlace,
} from "./replayData.ts";

/** How long playback waits on each step. */
const PLAY_MS = 1200;

/** Asks the workspace for one view. A view this viewer may not see answers 403. */
async function fetchReplay(recordId: string, view: ReplayViewName, fetchImpl: typeof fetch): Promise<{ status: number; data?: ReplayResponse; error?: string }> {
  const res = await fetchImpl(`/api/auth/replay?record=${encodeURIComponent(recordId)}&view=${view}`, {
    credentials: "same-origin",
    headers: { accept: "application/json" },
  });
  const text = await res.text();
  let body: unknown = null;
  try {
    body = JSON.parse(text);
  } catch {
    body = null;
  }
  if (!res.ok) {
    const error = (body as { error?: string } | null)?.error;
    return { status: res.status, error: error ?? `The replay did not load (${res.status}).` };
  }
  return { status: res.status, data: body as ReplayResponse };
}

/**
 * The step a loaded view opens on: a new view on the step that was showing; a
 * first load on the decision asked for (or at the start), on a step the
 * controls stop on. A link opens on exactly the decision it names; a pass that
 * changed nothing is folded away, so passes are shown then.
 */
function openingStep(
  steps: readonly ReplayStep[],
  kept: { place: StepPlace } | { ordinal: number } | null,
): { index: number; showPasses: boolean } {
  if (kept && "place" in kept) return { index: indexOfPlace(steps, kept.place), showPasses: false };
  if (kept && "ordinal" in kept) {
    const at = stepOfOrdinal(steps, kept.ordinal);
    return { index: at, showPasses: !!steps[at]?.quiet };
  }
  return { index: stopsOf(steps, false)[0] ?? 0, showPasses: false };
}

/** Fill the shared game store, read only, the way Phase's own replay page does. */
function enterSpectate(names: readonly [string, string]) {
  useGameStore.setState({
    gameId: "team-replay",
    gameMode: "spectate",
    adapter: null,
    legalActions: [],
    endContinuousEffectOffers: [],
    legalActionsByObject: {},
    activationBlockReasons: {},
    autoPassRecommended: false,
    spellCosts: {},
    stateHistory: [],
    turnCheckpoints: [],
  });
  useMultiplayerStore.setState({ playerNames: new Map([[0, names[0]], [1, names[1]]]) });
}

function leaveSpectate() {
  useGameStore.setState({ gameId: null, gameMode: null, gameState: null, adapter: null, waitingFor: null });
  useMultiplayerStore.setState({ playerNames: new Map() });
}

/**
 * (mtg-hillengine) The replay viewer for a recorded team match:
 * `/replay/team/<recordId>`. The board is the team table, read only; the log
 * on the right is grouped by turn; the bar below steps through the game.
 * `?view=both|0|1` picks the view and `?at=<ordinal>` the decision to open on.
 */
export function TeamReplayPage({ fetchImpl = fetch }: { fetchImpl?: typeof fetch }) {
  const { recordId = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const asked = params.get("view");
  /** The view asked for. The one on screen is `data.meta.view`: it changes only once the asked view has arrived. */
  const [want, setWant] = useState<ReplayViewName>(asked === "0" || asked === "1" ? asked : "both");
  const [data, setData] = useState<ReplayResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [index, setIndex] = useState(0);
  const [showPasses, setShowPasses] = useState(false);
  const [playing, setPlaying] = useState(false);
  /**
   * The step to keep in place when the view changes, by its place among the
   * log's decisions (a player's own view leaves out the other player's plays
   * they weren't shown); `?at=` is for opening on a decision.
   */
  const keep = useRef<{ place: StepPlace } | { ordinal: number } | null>(
    params.get("at") !== null && Number.isFinite(Number(params.get("at"))) ? { ordinal: Number(params.get("at")) } : null,
  );
  const shownView = data && data.meta.recordId === recordId ? data.meta.view : null;

  useEffect(() => {
    if (shownView === want) {
      // Back on the view that is showing before another view arrived.
      setLoading(false);
      return;
    }
    let live = true;
    setLoading(true);
    void (async () => {
      try {
        const got = await fetchReplay(recordId, want, fetchImpl);
        if (!live) return;
        setLoading(false);
        if (got.data) {
          // The view and the step it opens on change in one render: a render
          // with the new view's steps and the old view's index would show (and
          // let a click start from) a step that was never picked.
          const open = openingStep(got.data.replay.steps, keep.current);
          setData(got.data);
          setIndex(open.index);
          if (open.showPasses) setShowPasses(true);
          setError(null);
        } else {
          setError(got.error ?? "The replay did not load.");
          // Stay on the view that is showing.
          if (shownView) setWant(shownView);
        }
      } catch {
        if (!live) return;
        setLoading(false);
        setError("The replay did not load. Check your connection and try again.");
        if (shownView) setWant(shownView);
      }
    })();
    return () => {
      live = false;
    };
  }, [recordId, want, shownView, fetchImpl]);

  const steps = useMemo(() => data?.replay.steps ?? [], [data]);
  const boards = useMemo(() => (data ? buildBoards(data.replay.frames) : []), [data]);
  const stops = useMemo(() => stopsOf(steps, showPasses), [steps, showPasses]);
  const turns = useMemo(() => turnsOf(steps), [steps]);
  const names = useMemo<[string, string]>(() => data?.meta.players ?? ["Player 1", "Player 2"], [data]);

  useEffect(() => {
    if (!data) return;
    enterSpectate(names);
  }, [data, names]);
  useEffect(() => leaveSpectate, []);

  const board = boards[index] ?? null;
  useEffect(() => {
    if (!data) return;
    useGameStore.setState({ gameState: board, waitingFor: board?.waiting_for ?? null });
  }, [data, board]);

  const step = steps[index];

  const go = useCallback((to: number) => {
    setIndex(Math.max(0, Math.min(to, steps.length - 1)));
  }, [steps.length]);

  const next = useCallback(() => go(stepFrom(stops, index, 1)), [go, stops, index]);
  const prev = useCallback(() => go(stepFrom(stops, index, -1)), [go, stops, index]);
  const nextTurn = useCallback(() => go(turnStop(stops, turns, index, 1)), [go, stops, turns, index]);
  const prevTurn = useCallback(() => go(turnStop(stops, turns, index, -1)), [go, stops, turns, index]);

  // Playback stops at the end.
  useEffect(() => {
    if (!playing) return;
    const at = stepFrom(stops, index, 1);
    if (at === index) {
      setPlaying(false);
      return;
    }
    const timer = window.setTimeout(() => setIndex(at), PLAY_MS);
    return () => window.clearTimeout(timer);
  }, [playing, stops, index]);

  // ← → step, Shift+← → a turn, Space plays.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)) return;
      if (e.key === "ArrowRight") {
        e.preventDefault();
        setPlaying(false);
        if (e.shiftKey) nextTurn();
        else next();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        setPlaying(false);
        if (e.shiftKey) prevTurn();
        else prev();
      } else if (e.key === " ") {
        e.preventDefault();
        setPlaying((p) => !p);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [next, prev, nextTurn, prevTurn]);

  const pickView = (v: ReplayViewName) => {
    setPlaying(false);
    // The place is read when the view is picked, from the steps and step on
    // screen: read later, a new view's steps could meet the old view's step.
    if (data && data.replay.steps[index]) keep.current = { place: placeOf(data.replay.steps, index) };
    setWant(v);
  };
  // The address follows the view on screen.
  useEffect(() => {
    if (!shownView || params.get("view") === shownView) return;
    const nextParams = new URLSearchParams(params);
    nextParams.set("view", shownView);
    setParams(nextParams, { replace: true });
  }, [shownView, params, setParams]);

  const workspace = teamWorkspaceUrl();
  const back = data && workspace ? `${workspace.replace(/\/$/, "")}/#/sessions/${data.meta.sessionId}` : null;

  if (!data) {
    return (
      <div className="rv rv-center">
        <div>{error ?? (loading ? "Loading the replay…" : "")}</div>
        {error && back && <a href={back}>Back to the match</a>}
      </div>
    );
  }

  const meta = data.meta;
  const near = (meta.view === "1" ? 1 : 0) as PlayerId;
  const games = [...new Set(steps.map((s) => s.game))];
  const winnerOf = (n: number) => {
    const g = meta.games.find((x) => x.number === n);
    return g?.winner === "a" ? names[0] : g?.winner === "b" ? names[1] : null;
  };
  const gameStart = (n: number) => stops.find((s) => steps[s].game === n) ?? steps.findIndex((s) => s.game === n);
  const turnStart = (first: number, last: number) => stops.find((s) => s >= first && s <= last) ?? first;
  const views: Array<[ReplayViewName, string]> = [
    ["both", "Both hands"],
    ["0", `${names[0]}'s view`],
    ["1", `${names[1]}'s view`],
  ];

  return (
    <div className="rv">
      <header className="rv-top">
        {back && <a className="rv-back" href={back}>‹ Match</a>}
        <div className="rv-title">
          {names[0]} <span>vs</span> {names[1]}
        </div>
        <div className="rv-grow" />
        <div className="rv-access">
          {meta.access === "players" ? "Only the two players can watch" : "Teammates can see both hands"}
        </div>
        <div className="rv-seg" role="group" aria-label="View">
          {views.map(([v, label]) => (
            <button
              key={v}
              type="button"
              aria-pressed={meta.view === v}
              className={meta.view === v ? "on" : undefined}
              onClick={() => pickView(v)}
            >
              {label}
            </button>
          ))}
        </div>
      </header>

      <div className="rv-main">
        <div className="rv-table">
          <ReplayBoard near={near} names={names} bothHands={data.replay.hands === "both"} acting={step?.actor as PlayerId | undefined} />
          {step && !step.verified && (
            <div className="rv-gap" role="status">
              The replay lost track here. The board picks up again where the game was saved next.
            </div>
          )}
          {loading && <div className="rv-gap">Loading…</div>}
          {error && !loading && <div className="rv-gap" role="alert">{error}</div>}
        </div>
        <ReplayLog
          steps={steps}
          index={index}
          names={names}
          showPasses={showPasses}
          onShowPasses={setShowPasses}
          onPick={(i) => {
            setPlaying(false);
            go(i);
          }}
        />
      </div>

      <footer className="rv-bar">
        <div className="rv-row">
          <div className="rv-seg" role="group" aria-label="Game">
            {games.map((n) => (
              <button key={n} type="button" className={step?.game === n ? "on" : undefined} aria-pressed={step?.game === n} onClick={() => { setPlaying(false); go(gameStart(n)); }}>
                Game {n}
                {winnerOf(n) ? ` · ${winnerOf(n)}` : ""}
              </button>
            ))}
          </div>
          <div className="rv-grow" />
          <button type="button" className="rv-round" aria-label="Previous turn" onClick={() => { setPlaying(false); prevTurn(); }}>⏮</button>
          <button type="button" className="rv-round" aria-label="Back one step" onClick={() => { setPlaying(false); prev(); }}>‹</button>
          <button type="button" className="rv-play" aria-label={playing ? "Pause" : "Play"} onClick={() => setPlaying((p) => !p)}>
            {playing ? "❚❚" : "▶"}
          </button>
          <button type="button" className="rv-round" aria-label="Forward one step" onClick={() => { setPlaying(false); next(); }}>›</button>
          <button type="button" className="rv-round" aria-label="Next turn" onClick={() => { setPlaying(false); nextTurn(); }}>⏭</button>
          <div className="rv-grow" />
          <div className="rv-keys">← → step · Shift a turn · Space play</div>
        </div>
        <Timeline turns={turns.filter((t) => t.game === step?.game)} steps={steps} index={index} near={near} names={names} onPick={(first, last) => { setPlaying(false); go(turnStart(first, last)); }} />
      </footer>
    </div>
  );
}

function ReplayLog({
  steps,
  index,
  names,
  showPasses,
  onShowPasses,
  onPick,
}: {
  steps: ReplayResponse["replay"]["steps"];
  index: number;
  names: readonly [string, string];
  showPasses: boolean;
  onShowPasses: (on: boolean) => void;
  onPick: (index: number) => void;
}) {
  const game = steps[index]?.game;
  const current = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    current.current?.scrollIntoView?.({ block: "nearest" });
  }, [index]);
  const rows = steps
    .map((s, i) => ({ s, i }))
    .filter(({ s, i }) => s.game === game && (showPasses || !s.quiet || !s.verified || i === index));
  let lastTurn = -1;
  return (
    <aside className="rv-log" aria-label="Game log">
      <div className="rv-log-head">
        <b>Game {game}</b>
        <label>
          <input type="checkbox" checked={showPasses} onChange={(e) => onShowPasses(e.target.checked)} /> Show passes
        </label>
      </div>
      <div className="rv-log-body">
        {rows.map(({ s, i }) => {
          const head = s.turn !== lastTurn ? (
            <div key={`t${s.turn}:${i}`} className="rv-turn">
              {s.turn === 0 ? "Before the game" : `Turn ${s.turn}${s.active !== undefined ? ` · ${names[s.active]}` : ""}`}
            </div>
          ) : null;
          lastTurn = s.turn;
          const cls = ["rv-line", i === index ? "cur" : "", s.takenBack ? "back" : "", s.quiet ? "quiet" : "", s.kind === "start" ? "start" : ""].filter(Boolean).join(" ");
          return (
            <div key={i}>
              {head}
              <button type="button" ref={i === index ? current : undefined} className={cls} aria-current={i === index ? "step" : undefined} onClick={() => onPick(i)}>
                <span className="rv-text">
                  {withNames(s.label, names)}
                  {s.takenBack && <em> · taken back</em>}
                  {!s.verified && <em> · not replayed</em>}
                </span>
                <span className="rv-ms">{thinkTime(s.ms)}</span>
              </button>
            </div>
          );
        })}
      </div>
    </aside>
  );
}

/** Two lanes of turns: the far player's turns on top, the near player's below, like the board. */
function Timeline({
  turns,
  steps,
  index,
  near,
  names,
  onPick,
}: {
  turns: ReturnType<typeof turnsOf>;
  steps: ReplayResponse["replay"]["steps"];
  index: number;
  near: PlayerId;
  names: readonly [string, string];
  onPick: (first: number, last: number) => void;
}) {
  if (!turns.length) return <div className="rv-lanes" />;
  const first = turns[0].first;
  const last = turns[turns.length - 1].last;
  const span = Math.max(1, last - first + 1);
  const pct = (i: number) => `${((i - first) / span) * 100}%`;
  return (
    <div className="rv-lanes" aria-label="Timeline">
      {turns.map((t) => (
        <button
          key={`${t.game}:${t.turn}:${t.first}`}
          type="button"
          className={`rv-turnseg${t.active === near ? " near" : ""}${index >= t.first && index <= t.last ? " cur" : ""}`}
          style={{ left: pct(t.first), width: `calc(${(((t.last - t.first + 1) / span) * 100).toFixed(3)}% - 2px)` }}
          aria-label={`Turn ${t.turn}${t.active !== undefined ? `, ${names[t.active]}` : ""}`}
          onClick={() => onPick(t.first, t.last)}
        >
          <span>{t.turn || ""}</span>
          {steps.slice(t.first, t.last + 1).map((s, k) =>
            s.quiet || s.kind === "start" ? null : (
              <i key={k} className={s.actor === near ? "near" : "far"} style={{ left: `${((k + 0.5) / (t.last - t.first + 1)) * 100}%` }} />
            ),
          )}
        </button>
      ))}
      <div className="rv-handle" style={{ left: pct(index) }} />
    </div>
  );
}
