import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";

import type { LobbyGame, MatchType } from "../../adapter/types.ts";
import { assistFromQuery, assistQueryValue } from "../../config/assist.ts";
import { TEAM_FORMAT } from "../../config/teamMode.ts";
import { ACTIVE_DECK_KEY, loadSavedDeck } from "../../constants/storage.ts";
import { GOLDFISH_DIFFICULTY } from "../../constants/ai.ts";
import { captureLaunchDeck, submitParsedDeck } from "../../services/deckSubmission.ts";
import { clearWsSession } from "../../services/multiplayerSession.ts";
import { saveActiveGame, useGameStore } from "../../stores/gameStore.ts";
import { FORMAT_DEFAULTS, useMultiplayerStore, type LobbySource } from "../../stores/multiplayerStore.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";
import { bracketToEngineTier } from "../../types/bracketEstimate.ts";
import "./teamTable.css";
import "./teamStart.css";

/** Who the player wants to play, from the workspace's Play sheet. */
export type Opponent = "teammate" | "bot" | "goldfish";

const DECK_WAIT_MS = 30_000;
/** How long to look for a teammate's open game before opening one. */
const LOBBY_SETTLE_MS = 1500;

function readOpponent(value: string | null): Opponent {
  return value === "bot" || value === "goldfish" ? value : "teammate";
}

/**
 * The team bot's AI label. The bot does not see hidden cards: it reads hands
 * from what the table can see (engine `phase_ai::hand_reading`), at the
 * strength the workspace asks for (?read=counts|standard|full, default
 * standard). `?read=perfect` is upstream Phase's bot, which sees every card.
 * `?lists=closed` keeps your list from it: it assumes you are on one of the
 * team's decks (config/teamClosedDecklists.ts).
 */
export function teamBotDifficulty(read: string | null, lists: string | null = null): string {
  const level = read?.toLowerCase();
  if (level === "perfect") return "Medium";
  const strength = level === "counts" || level === "full" ? level : "standard";
  const closed = lists?.toLowerCase() === "closed" ? "+lists=closed" : "";
  return `Medium+read=${strength}${closed}`;
}

function readMatch(value: string | null): MatchType {
  return value?.toLowerCase() === "bo1" ? "Bo1" : "Bo3";
}

/** A teammate's game this player can join: Standard, a server game, a seat free, not their own. */
export function joinable(game: LobbyGame, me: string): boolean {
  return (
    (game.format == null || game.format === TEAM_FORMAT)
    && game.is_p2p !== true
    && game.draft_metadata == null
    && !game.has_password
    && (game.current_players ?? 1) < (game.max_players ?? 2)
    && game.host_name !== me
  );
}

function waited(createdAt: number): string {
  const seconds = Math.max(0, Math.round(Date.now() / 1000 - createdAt));
  if (seconds < 60) return "just now";
  const minutes = Math.round(seconds / 60);
  return `${minutes} min`;
}

/**
 * Team builds: where the workspace's Play button lands. The deck, best-of and
 * opponent are already chosen there, so this page only connects: against the
 * bot it goes straight into the game; against a teammate it joins a
 * teammate's open game or opens one and waits. Phase's own setup page stays
 * at /setup for anything else.
 */
export function TeamStart() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  // applyDeckQueryParam has already moved ?deck= into the active deck.
  const [deckName] = useState(() => params.get("deck")?.trim() || localStorage.getItem(ACTIVE_DECK_KEY));
  const opponent = readOpponent(params.get("vs"));
  const matchType = readMatch(params.get("match"));
  // Rehearsal, practice or review: the host's pick holds for the whole match.
  const assist = assistFromQuery(params.get("assist"));
  const me = teamProfileName() ?? useMultiplayerStore.getState().displayName;

  const [deckReady, setDeckReady] = useState(() => deckName != null && loadSavedDeck(deckName) != null);
  const [deckMissing, setDeckMissing] = useState(false);
  const [games, setGames] = useState<{ game: LobbyGame; source: LobbySource }[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const hostingStatus = useMultiplayerStore((s) => s.hostingStatus);
  const hostingServer = useMultiplayerStore((s) => s.hostingServer);
  const triedHost = useRef(false);

  // The team feed may still be loading the deck when the page opens.
  useEffect(() => {
    if (deckReady || deckName == null) return;
    const started = Date.now();
    const timer = window.setInterval(() => {
      if (loadSavedDeck(deckName)) {
        setDeckReady(true);
        window.clearInterval(timer);
      } else if (Date.now() - started > DECK_WAIT_MS) {
        setDeckMissing(true);
        window.clearInterval(timer);
      }
    }, 400);
    return () => window.clearInterval(timer);
  }, [deckName, deckReady]);

  const playBot = useCallback(() => {
    const difficulty = opponent === "goldfish" ? GOLDFISH_DIFFICULTY : teamBotDifficulty(params.get("read"), params.get("lists"));
    const formatConfig = FORMAT_DEFAULTS[TEAM_FORMAT];
    const gameId = crypto.randomUUID();
    saveActiveGame({ id: gameId, mode: "ai", difficulty, aiSeats: [{ difficulty, deckId: null }], formatConfig });
    useGameStore.setState({ gameId });
    const assistParam = assist === "Practice" ? "" : `&assist=${assistQueryValue(assist)}`;
    navigate(
      `/game/${gameId}?mode=ai&difficulty=${encodeURIComponent(difficulty)}&format=${TEAM_FORMAT}&players=2&match=${matchType.toLowerCase()}${assistParam}`,
      { replace: true, state: { formatConfig } },
    );
  }, [navigate, opponent, matchType, params, assist]);

  useEffect(() => {
    if (deckReady && opponent !== "teammate") playBot();
  }, [deckReady, opponent, playBot]);

  // Teammates' open games on the team server.
  useEffect(() => {
    if (opponent !== "teammate") return;
    let cancelled = false;
    let detach: (() => void) | null = null;
    const listings = new Map<string, { source: LobbySource; games: LobbyGame[] }>();
    void useMultiplayerStore.getState().subscribeLobby((list, source) => {
      if (cancelled) return;
      listings.set(source.url, { source, games: list });
      setGames([...listings.values()].flatMap((l) => l.games.map((game) => ({ game, source: l.source }))));
    }).then((d) => {
      if (cancelled) d?.();
      else if (d === null) setError("Can't reach the game server.");
      else detach = d;
    });
    return () => {
      cancelled = true;
      detach?.();
    };
  }, [opponent]);

  const open = (games ?? []).filter(({ game }) => joinable(game, me));
  const myCode = useMultiplayerStore((s) => s.hostGameCode);
  const others = open.filter(({ game }) => game.game_code !== myCode);

  const host = useCallback(async () => {
    if (!deckName || !hostingServer) {
      setError("No game server is set up for hosting.");
      return;
    }
    const launch = captureLaunchDeck(deckName);
    if (!launch.parsedDeck) return;
    setBusy(true);
    setError(null);
    try {
      const store = useMultiplayerStore.getState();
      const socket = await store.ensureSubscriptionSocket(hostingServer);
      if (socket?.serverInfo.mode !== "Full") {
        setError("Can't reach the game server.");
        return;
      }
      const deck = {
        ...await submitParsedDeck(launch.parsedDeck, undefined, launch.presentation),
        bracket_tier: bracketToEngineTier(launch.bracket),
        combo_declaration: launch.combo,
      };
      store.startHosting(
        {
          displayName: me,
          public: true,
          password: "",
          timerSeconds: null,
          formatConfig: FORMAT_DEFAULTS[TEAM_FORMAT],
          matchType,
          loopDetection: { type: "Off" },
          assist,
          aiSeats: [],
          startWhenFull: true,
          ranked: false,
          roomName: null,
        },
        deck,
        hostingServer,
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn't open a game.");
    } finally {
      setBusy(false);
    }
  }, [deckName, hostingServer, matchType, assist, me]);

  const join = useCallback((game: LobbyGame, source: LobbySource) => {
    if (!deckName) return;
    const store = useMultiplayerStore.getState();
    if (store.hostingStatus !== "idle") store.cancelHosting();
    const launchDeck = captureLaunchDeck(deckName);
    clearWsSession();
    const gameId = crypto.randomUUID();
    saveActiveGame({ id: gameId, mode: "online", difficulty: "" });
    useGameStore.setState({ gameId });
    const q = new URLSearchParams({ mode: "join", code: game.game_code, server: source.url });
    navigate(`/game/${gameId}?${q}`, { replace: true, state: { launchDeck } });
  }, [deckName, navigate]);

  // Nobody waiting once the list has settled: open a game and wait for a teammate.
  useEffect(() => {
    if (opponent !== "teammate" || !deckReady || games == null || triedHost.current) return;
    if (hostingStatus !== "idle") {
      triedHost.current = true;
      return;
    }
    const timer = window.setTimeout(() => {
      if (triedHost.current) return;
      triedHost.current = true;
      if (others.length === 0) void host();
    }, LOBBY_SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [opponent, deckReady, games, hostingStatus, others.length, host]);

  const leave = () => {
    if (useMultiplayerStore.getState().hostingStatus !== "idle") useMultiplayerStore.getState().cancelHosting();
    navigate("/setup");
  };

  const hosting = hostingStatus !== "idle";
  let status: string;
  if (deckName == null) status = "No deck was picked.";
  else if (deckMissing) status = `${deckName} isn't in the team decks.`;
  else if (!deckReady) status = "Getting your deck…";
  else if (opponent !== "teammate") status = "Starting…";
  else if (hostingStatus === "connecting" || busy) status = "Opening a game…";
  else if (hosting) status = "Waiting for a teammate";
  else if (others.length) status = others.length === 1 ? `${others[0].game.host_name} is waiting` : "Teammates are waiting";
  else status = "Looking for teammates…";

  return (
    <main className="tt tt-start">
      <div className="tt-start-box">
        <div className="tt-start-deck">
          {deckName ?? "No deck"} <span>· {matchType === "Bo3" ? "Best of three" : "One game"}{assist !== "Practice" && ` · ${assist}`}</span>
        </div>
        <h1>{status}</h1>
        {hosting && hostingStatus === "waiting" && (
          <p className="tt-start-sub">Your teammate picks Play → Teammate in the workspace and lands here.</p>
        )}
        {opponent === "teammate" && deckReady && others.length > 0 && (
          <ul className="tt-start-games">
            {others.map(({ game, source }) => (
              <li key={`${source.url}:${game.game_code}`}>
                <span className="grow">{game.room_name || game.host_name}</span>
                <span className="muted">{waited(game.created_at)}</span>
                <button type="button" className="tt-btn tt-go" onClick={() => join(game, source)}>
                  Join
                </button>
              </li>
            ))}
          </ul>
        )}
        {opponent === "teammate" && deckReady && others.length > 0 && assist !== "Practice" && (
          <p className="tt-start-sub">A game you join keeps its host's settings.</p>
        )}
        {opponent === "teammate" && deckReady && !hosting && !busy && others.length > 0 && (
          <button type="button" className="tt-btn tt-quiet" onClick={() => void host()}>
            Open my own game instead
          </button>
        )}
        {error && <p className="tt-start-error">{error}</p>}
        <div className="tt-start-foot">
          {hosting && (
            <button type="button" className="tt-btn tt-quiet" onClick={() => useMultiplayerStore.getState().cancelHosting()}>
              Stop waiting
            </button>
          )}
          <Link to="/setup" onClick={(e) => { e.preventDefault(); leave(); }}>
            Other ways to play
          </Link>
        </div>
      </div>
    </main>
  );
}
