import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useLocation, useNavigate, useSearchParams } from "react-router";

import { persistedGameStateView, type GameFormat, type LobbyGame, type MatchType } from "../../adapter/types.ts";
import { ASSIST_LABEL, assistFromQuery, assistQueryValue } from "../../config/assist.ts";
import { teamDecklists } from "../../config/decklists.ts";
import { TEAM_FORMAT, teamDecksFeedId, teamFormat } from "../../config/teamMode.ts";
import { ACTIVE_DECK_KEY, loadSavedDeck } from "../../constants/storage.ts";
import { GOLDFISH_DIFFICULTY } from "../../constants/ai.ts";
import { feedDeckCatalogId, savedDeckCatalogId } from "../../services/deckCatalog.ts";
import { captureLaunchDeck, submitParsedDeck } from "../../services/deckSubmission.ts";
import { evaluateDeckCompatibility } from "../../services/deckCompatibility.ts";
import { clearWsSession, loadWsSession } from "../../services/multiplayerSession.ts";
import { loadActiveGame, loadGame, saveActiveGame, useGameStore, type ActiveGameMeta } from "../../stores/gameStore.ts";
import { FORMAT_DEFAULTS, useMultiplayerStore, type LobbySource } from "../../stores/multiplayerStore.ts";
import { teamProfileName, teamWorkspaceUrl } from "../../stores/teamIdentity.ts";
import { botDeckLoaded, botDeckNameTaken, deckNameTakenLocally, feedEntryAt, pickedDeckLoaded } from "./teamDeck.ts";
import { bracketToEngineTier } from "../../types/bracketEstimate.ts";
import { gameAddress, gameIdForCode, seatBelongsTo } from "./gameAddress.ts";
import "./teamTable.css";
import "./teamStart.css";

/** Who the player wants to play, from the workspace's Play sheet. */
export type Opponent = "teammate" | "bot" | "goldfish";

const DECK_WAIT_MS = 30_000;
const BOT_DECK_WAIT_MS = 10_000;
/** How long to look for a teammate's open game before opening one (links from before the workspace lobby). */
const LOBBY_SETTLE_MS = 1500;
/** How often a host waiting on a workspace lobby game tells the workspace it is still there. */
const LOBBY_CHECK_IN_MS = 15_000;
const LOBBY_CODE = /^[A-Z0-9]{6}$/;

/** What the workspace answers a waiting host: whether the game is still listed, who took the seat, the invite link. */
interface LobbyCheckIn { status?: "open" | "started" | "closed"; joiner?: string; invite?: string }

/** Tell the workspace's lobby how a hosted game stands (team sign-in only; quietly does nothing elsewhere). */
async function lobbyCheckIn(id: string, status: "waiting" | "started" | "closed", keepalive = false, joiner?: string): Promise<LobbyCheckIn | null> {
  try {
    const res = await fetch("/api/auth/lobby", {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      // At the start: who actually took the seat, which may not be who the workspace last saw claim it.
      body: JSON.stringify(joiner ? { id, status, joiner } : { id, status }),
      keepalive,
    });
    return res.ok ? ((await res.json()) as LobbyCheckIn) : null;
  } catch {
    return null;
  }
}

/**
 * Give up the seat this player was joining in a workspace lobby game (team sign-in only). `claim`
 * names this page's own claim, so a late request can't give up a newer one.
 */
async function lobbyLeave(code: string, claim: string | null): Promise<void> {
  try {
    await fetch("/api/auth/lobby/leave", {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(claim ? { code, claim } : { code }),
      keepalive: true,
    });
  } catch {
    /* the claim lapses on its own */
  }
}

/** Two soft notes when a teammate takes the seat, for a host looking at another tab. Quietly nothing if audio is blocked. */
function joinChime(): void {
  try {
    const ac = new AudioContext();
    const play = () => {
      const t = ac.currentTime + 0.01;
      [660, 880].forEach((hz, i) => {
        const osc = ac.createOscillator();
        const gain = ac.createGain();
        osc.frequency.value = hz;
        gain.gain.setValueAtTime(0, t + i * 0.16);
        gain.gain.linearRampToValueAtTime(0.08, t + i * 0.16 + 0.01);
        gain.gain.exponentialRampToValueAtTime(0.0001, t + i * 0.16 + 0.4);
        osc.connect(gain).connect(ac.destination);
        osc.start(t + i * 0.16);
        osc.stop(t + i * 0.16 + 0.42);
      });
      window.setTimeout(() => void ac.close(), 1000);
    };
    if (ac.state === "running") play();
    else void ac.resume().then(play).catch(() => void ac.close());
  } catch {
    // No audio here.
  }
}

function readOpponent(value: string | null): Opponent {
  return value === "bot" || value === "goldfish" ? value : "teammate";
}

/**
 * The strongest bot. Measured in ai-duel (docs/hand-reading.md), VeryHard won
 * 48% of 700 games against Medium and takes about 2.5 times as long, so the
 * strongest bot is Medium, reading at Standard (the best-calibrated strength).
 */
export const STRONGEST_BOT = { level: "Medium", read: "standard" } as const;
/** A typical player: Easy, which won 41.5% of 800 games against Medium. */
export const TYPICAL_BOT = { level: "Easy", read: "standard" } as const;

/**
 * The team bot's AI label. The bot does not see hidden cards: it reads hands
 * from what the table can see (engine `phase_ai::hand_reading`). `?style=`
 * picks how it plays: `strongest` (the default) or `typical`. `?read=` overrides
 * the reading strength (counts|standard|full); `?read=perfect` is upstream
 * Phase's bot, which sees every card. `?lists=closed` keeps your list from it:
 * it assumes you are on one of the team's decks (config/teamClosedDecklists.ts).
 */
export function teamBotDifficulty(read: string | null, lists: string | null = null, style: string | null = null): string {
  const bot = style?.toLowerCase() === "typical" ? TYPICAL_BOT : STRONGEST_BOT;
  const level = read?.toLowerCase();
  if (level === "perfect") return bot.level;
  const strength = level === "counts" || level === "standard" || level === "full" ? level : bot.read;
  const closed = lists?.toLowerCase() === "closed" ? "+lists=closed" : "";
  return `${bot.level}+read=${strength}${closed}`;
}

/**
 * The bot's deck from `?bot=` (its name in the format's team feed), as an AI deck
 * catalog id, or null for a random deck. Team decks are mirrored as saved
 * decks under their feed names; the mirror plays when it is the feed's copy at
 * the picked `?botVersion=`. Otherwise the feed entry plays, never a deck of
 * the player's own that has the same name.
 */
export function teamBotDeckId(name: string | null, format: string | null = null, version: string | null = null): string | null {
  const trimmed = name?.trim();
  if (!trimmed) return null;
  return botDeckLoaded(trimmed, version, format) ? savedDeckCatalogId(trimmed) : feedDeckCatalogId(teamDecksFeedId(format), trimmed);
}

function readMatch(value: string | null): MatchType {
  return value?.toLowerCase() === "bo1" ? "Bo1" : "Bo3";
}

/**
 * A teammate's game this player can join: in the format the player came to play
 * (a game with no format is Standard's), a server game, a seat free, not their own.
 */
export function joinable(game: LobbyGame, me: string, format: GameFormat = TEAM_FORMAT): boolean {
  return (
    (game.format ?? TEAM_FORMAT) === format
    && game.is_p2p !== true
    && game.draft_metadata == null
    && !game.has_password
    && (game.current_players ?? 1) < (game.max_players ?? 2)
    && game.host_name !== me
  );
}

/** "Wish may not work right.", naming up to two cards. */
export function gapLine(names: readonly string[]): string | null {
  if (names.length === 0) return null;
  const who = names.length <= 2 ? names.join(" and ") : `${names[0]} and ${names.length - 1} other cards`;
  return `${who} may not work right.`;
}

function waited(createdAt: number): string {
  const seconds = Math.max(0, Math.round(Date.now() / 1000 - createdAt));
  if (seconds < 60) return "just now";
  const minutes = Math.round(seconds / 60);
  return `${minutes} min`;
}

/** A game this browser can go back to: a team server game or an unfinished bot game. */
interface Unfinished {
  meta: ActiveGameMeta;
  against: string;
}

/** The teammate game this browser still holds a seat in, if it remembers that game's page. */
function heldTeammateGame(): Unfinished | null {
  const session = loadWsSession();
  if (!session || session.terminalOnly) return null;
  const owner = gameIdForCode(session.gameCode);
  return owner ? { meta: { id: owner, mode: "online", difficulty: "" }, against: "Against a teammate" } : null;
}

/**
 * The saved game this browser can still rejoin, if any. A finished bot game doesn't count.
 * A seat in a teammate game comes first: a bot or goldfish game started on the side moves the
 * "last game" pointer but leaves that seat held, and a teammate is waiting at that table.
 */
export async function findUnfinishedGame(): Promise<Unfinished | null> {
  const meta = loadActiveGame();
  if (!meta) return heldTeammateGame();
  if (meta.mode === "online") {
    const session = loadWsSession();
    if (!session || session.terminalOnly) return null;
    if (seatBelongsTo(meta.id, session.gameCode)) return { meta, against: "Against a teammate" };
    // The saved seat is another game's: offer that game, if this browser remembers its page.
    const owner = gameIdForCode(session.gameCode);
    return owner ? { meta: { ...meta, id: owner }, against: "Against a teammate" } : null;
  }
  const held = heldTeammateGame();
  if (held) return held;
  if (meta.mode !== "ai" || meta.nativeSession) return null;
  const saved = await loadGame(meta.id).catch(() => null);
  if (!saved) return null;
  const state = persistedGameStateView(saved);
  if (state.waiting_for?.type === "GameOver") return null;
  const who = meta.difficulty === GOLDFISH_DIFFICULTY ? "Goldfish" : "Against the bot";
  return { meta, against: `${who} · turn ${state.turn_number}` };
}

/** `?resume=` names a teammate game by its code; "1" takes any saved game. */
function resumeMatches(meta: ActiveGameMeta, resume: string | null): boolean {
  if (!resume || resume === "1") return true;
  if (meta.mode !== "online") return false;
  return loadWsSession()?.gameCode?.toUpperCase() === resume.toUpperCase();
}

/** The game page for a saved game: the address it was opened with, else as Phase's own Resume Game opens it. */
function resumeRoute(meta: ActiveGameMeta): string {
  const opened = gameAddress(meta.id);
  if (opened) return opened;
  return meta.mode === "online"
    ? `/game/${meta.id}?mode=host`
    : `/game/${meta.id}?mode=ai&difficulty=${encodeURIComponent(meta.difficulty)}`;
}

/**
 * Team builds: where the workspace's Play button lands. A player who closed a
 * game's tab and pressed Play again is asked first whether to go back to it,
 * since a new game replaces it here and an abandoned teammate game is forfeited.
 */
export function TeamStart() {
  const navigate = useNavigate();
  const [params] = useSearchParams();
  // A game this page started that couldn't begin comes back here with the reason.
  const startError = (useLocation().state as { startError?: unknown } | null)?.startError;
  // The workspace's Rejoin link: /start?resume=<game code> goes straight back to that game.
  // `resume=1` takes whatever game this browser has.
  const resumeParam = params.get("resume");
  const resume = resumeParam != null;
  const [unfinished, setUnfinished] = useState<Unfinished | null | undefined>(undefined);
  const [startNew, setStartNew] = useState(false);
  useEffect(() => {
    let live = true;
    void findUnfinishedGame().then(
      (found) => live && setUnfinished(found && (!resume || resumeMatches(found.meta, resumeParam)) ? found : null),
      () => live && setUnfinished(null),
    );
    return () => {
      live = false;
    };
  }, [resume, resumeParam]);
  const back = useCallback((meta: ActiveGameMeta) => {
    // This page was opened for a new lobby game: give it up so it doesn't hold a listing or a seat.
    const lobbyId = params.get("lobby");
    const joinCode = params.get("join");
    if (lobbyId) void lobbyCheckIn(lobbyId, "closed", true);
    if (joinCode && LOBBY_CODE.test(joinCode)) void lobbyLeave(joinCode, params.get("claim"));
    useGameStore.setState({ gameId: meta.id });
    navigate(resumeRoute(meta), { replace: true });
  }, [navigate, params]);
  useEffect(() => {
    if (resume && unfinished) back(unfinished.meta);
  }, [resume, unfinished, back]);

  if (typeof startError === "string") {
    const workspace = teamWorkspaceUrl();
    return (
      <main className="tt tt-start">
        <div className="tt-start-box">
          <h1>The game couldn't start</h1>
          <p className="tt-start-error">{startError}</p>
          {workspace && (
            <div className="tt-start-foot">
              <a className="tt-btn tt-quiet" href={workspace}>Back to the workshop</a>
            </div>
          )}
        </div>
      </main>
    );
  }
  if (unfinished === undefined || (resume && unfinished)) return <main className="tt tt-start" />;
  if (resume) {
    const workspace = teamWorkspaceUrl();
    return (
      <main className="tt tt-start">
        <div className="tt-start-box">
          <h1>This browser has no game to go back to</h1>
          <p className="tt-start-sub">The game has ended, or it was played in another browser. Open it from that browser.</p>
          {workspace && (
            <div className="tt-start-foot">
              <a className="tt-btn tt-quiet" href={workspace}>Back to the workshop</a>
            </div>
          )}
        </div>
      </main>
    );
  }
  if (!unfinished || startNew) return <TeamStartFlow />;
  return (
    <main className="tt tt-start">
      <div className="tt-start-box">
        <h1>You have a game in progress</h1>
        <p className="tt-start-sub">
          {unfinished.against}. {unfinished.meta.mode === "online" ? "Starting a new game leaves it unfinished." : "Starting a new game replaces it."}
        </p>
        <div className="tt-start-foot">
          <button type="button" className="tt-btn tt-go" onClick={() => back(unfinished.meta)}>Go back to it</button>
          <button type="button" className="tt-btn tt-quiet" onClick={() => setStartNew(true)}>Start the new game</button>
        </div>
      </div>
    </main>
  );
}

/**
 * Team builds: where the workspace's Play button lands. The deck, best-of and
 * opponent are already chosen there, so this page only connects: against the
 * bot it goes straight into the game; against a teammate it joins a
 * teammate's open game or opens one and waits. Phase's own setup page stays
 * at /setup for anything else.
 */
function TeamStartFlow() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  // applyDeckQueryParam has already moved ?deck= into the active deck.
  const [deckName] = useState(() => params.get("deck")?.trim() || localStorage.getItem(ACTIVE_DECK_KEY));
  const opponent = readOpponent(params.get("vs"));
  // The workspace names the deck's format; its decks come from that format's team feed.
  const format = teamFormat(params.get("format"));
  const matchType = readMatch(params.get("match"));
  // Rehearsal, practice or review: the host's pick holds for the whole match.
  const assist = assistFromQuery(params.get("assist"));
  // Open or closed decklists: the host's pick, like table help. Closed lists mean
  // "one of the team's decks", which only Standard has, so other formats are open.
  const decklists = teamDecklists(format === TEAM_FORMAT ? params.get("lists") : null);
  const me = teamProfileName() ?? useMultiplayerStore.getState().displayName;
  // The workspace lobby: ?lobby=<id>&code=<CODE> opens that listed game under its code and waits;
  // ?join=<CODE> joins a teammate's listed game. Without either, the older look-then-host below.
  const lobbyId = opponent === "teammate" && LOBBY_CODE.test(params.get("code") ?? "") ? params.get("lobby") : null;
  const lobbyCode = lobbyId ? params.get("code") : null;
  const joinCode = opponent === "teammate" && !lobbyId && LOBBY_CODE.test(params.get("join") ?? "") ? params.get("join") : null;
  const legacy = opponent === "teammate" && !lobbyId && !joinCode;
  const [lobbyClosed, setLobbyClosed] = useState(false);
  const [joiner, setJoiner] = useState<string | null>(null);
  const [invite, setInvite] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  // The deck version the workspace picked: an older list cached under the same name waits for the feed.
  const version = params.get("version");
  const [deckReady, setDeckReady] = useState(() => deckName != null && pickedDeckLoaded(deckName, version, format));
  const [deckMissing, setDeckMissing] = useState(false);
  const [games, setGames] = useState<{ game: LobbyGame; source: LobbySource }[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const hostingStatus = useMultiplayerStore((s) => s.hostingStatus);
  const hostingFailure = useMultiplayerStore((s) => s.hostingFailure);
  const hostingServer = useMultiplayerStore((s) => s.hostingServer);
  const triedHost = useRef(false);
  // This page asked the server for a game: only then is the store's failure reason about it. Another
  // room this browser had saved may fail to come back while the page is open.
  const [asked, setAsked] = useState(false);
  // Set once the player leaves this page, so a game still being set up isn't opened after all.
  const left = useRef(false);
  useEffect(() => {
    // StrictMode mounts twice in development: reset after its trial unmount.
    left.current = false;
    return () => {
      left.current = true;
    };
  }, []);

  // The team feed may still be loading the deck when the page opens.
  useEffect(() => {
    if (deckReady || deckName == null) return;
    const started = Date.now();
    const timer = window.setInterval(() => {
      if (pickedDeckLoaded(deckName, version, format)) {
        setDeckReady(true);
        window.clearInterval(timer);
      } else if (Date.now() - started > DECK_WAIT_MS) {
        setDeckMissing(true);
        window.clearInterval(timer);
      }
    }, 400);
    return () => window.clearInterval(timer);
  }, [deckName, deckReady, version, format]);

  // The bot's deck from the workspace may be newer than this browser's copy of the team feed.
  // Wait for it like the player's deck. Then the feed entry plays if it is the picked version
  // (or the link names none); an older one doesn't start. Neither does a deck of the player's
  // own with the bot deck's name, which hides the team's list.
  const botName = opponent === "bot" ? params.get("bot")?.trim() || null : null;
  const botVersion = botName ? params.get("botVersion") : null;
  const [botReady, setBotReady] = useState(() => botName == null || botDeckLoaded(botName, botVersion, format));
  const [botMissing, setBotMissing] = useState<"taken" | "older" | "absent" | null>(null);
  useEffect(() => {
    if (botReady || botName == null) return;
    const started = Date.now();
    const timer = window.setInterval(() => {
      if (botDeckLoaded(botName, botVersion, format)) {
        setBotReady(true);
        window.clearInterval(timer);
      } else if (botDeckNameTaken(botName, format)) {
        setBotMissing("taken");
        window.clearInterval(timer);
      } else if (Date.now() - started > BOT_DECK_WAIT_MS) {
        // A link without a version (an older workspace) plays whatever the feed has, as before.
        if (!botVersion || feedEntryAt(botName, botVersion, format)) setBotReady(true);
        else setBotMissing(feedEntryAt(botName, null, format) ? "older" : "absent");
        window.clearInterval(timer);
      }
    }, 400);
    return () => window.clearInterval(timer);
  }, [botName, botVersion, botReady, format]);

  const playBot = useCallback(() => {
    // Closed lists mean "one of the team's decks", which only Standard has.
    const difficulty = opponent === "goldfish" ? GOLDFISH_DIFFICULTY : teamBotDifficulty(params.get("read"), decklists.toLowerCase(), params.get("style"));
    // Bot and goldfish games stop where team matches do (MTGO-style fixed
    // stops), so practice feels like the real thing.
    const formatConfig = { ...FORMAT_DEFAULTS[format], fixed_stops: true };
    const gameId = crypto.randomUUID();
    const deckId = opponent === "bot" ? teamBotDeckId(params.get("bot"), format, params.get("botVersion")) : null;
    const aiSeats = [{ difficulty, deckId }];
    saveActiveGame({ id: gameId, mode: "ai", difficulty, aiSeats, formatConfig });
    useGameStore.setState({ gameId });
    const assistParam = assist === "Practice" ? "" : `&assist=${assistQueryValue(assist)}`;
    // A goldfish has no list to show.
    const listsParam = opponent === "goldfish" ? "" : `&lists=${decklists.toLowerCase()}`;
    navigate(
      `/game/${gameId}?mode=ai&difficulty=${encodeURIComponent(difficulty)}&format=${format}&players=2&match=${matchType.toLowerCase()}${assistParam}${listsParam}`,
      // The deck this page loaded goes with the game, as in a teammate game: the active deck
      // in storage is shared by every tab, and another Play link may change it while this game loads.
      // The bot's seat goes with it too, for Play again: another tab's bot game replaces the saved one.
      { replace: true, state: { formatConfig, launchDeck: captureLaunchDeck(deckName), aiSeats } },
    );
  }, [navigate, opponent, matchType, params, assist, format, decklists, deckName]);

  useEffect(() => {
    if (deckReady && botReady && opponent !== "teammate") playBot();
  }, [deckReady, botReady, opponent, playBot]);

  // While a teammate game opens or waits, say which of the deck's cards the engine may not play right.
  const [gaps, setGaps] = useState<string[]>([]);
  useEffect(() => {
    if (!deckReady || !deckName || opponent !== "teammate") return;
    const deck = loadSavedDeck(deckName);
    if (!deck) return;
    let live = true;
    evaluateDeckCompatibility(deck, { selectedFormat: format })
      .then((r) => { if (live) setGaps((r.coverage?.unsupported_cards ?? []).map((c) => c.name)); })
      .catch(() => { /* no line without the check */ });
    return () => { live = false; };
  }, [deckReady, deckName, opponent, format]);

  // Teammates' open games on the team server.
  useEffect(() => {
    if (!legacy) return;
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
  }, [legacy]);

  const open = (games ?? []).filter(({ game }) => joinable(game, me, format));
  const myCode = useMultiplayerStore((s) => s.hostGameCode);
  const others = open.filter(({ game }) => game.game_code !== myCode);

  const host = useCallback(async () => {
    if (!deckName || !hostingServer) {
      setError("No game server is set up for hosting.");
      return;
    }
    const launch = captureLaunchDeck(deckName);
    if (!launch.parsedDeck) {
      setError(`${deckName} couldn't be loaded.`);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const store = useMultiplayerStore.getState();
      const socket = await store.ensureSubscriptionSocket(hostingServer);
      if (left.current) return;
      if (socket?.serverInfo.mode !== "Full") {
        setError("Can't reach the game server.");
        return;
      }
      const deck = {
        ...await submitParsedDeck(launch.parsedDeck, undefined, launch.presentation),
        bracket_tier: bracketToEngineTier(launch.bracket),
        combo_declaration: launch.combo,
      };
      if (left.current) return;
      setAsked(true);
      store.startHosting(
        {
          displayName: me,
          public: true,
          password: "",
          timerSeconds: null,
          formatConfig: FORMAT_DEFAULTS[format],
          matchType,
          // Modern decks win by repeating a loop (Samwise with Cauldron Familiar), so
          // the engine offers to repeat it a chosen number of times. Standard's don't.
          loopDetection: { type: format === "Modern" ? "Interactive" : "Off" },
          assist,
          decklists,
          aiSeats: [],
          startWhenFull: true,
          ranked: false,
          roomName: null,
          // A lobby game is listed by the workspace and joined by its code, so the server's own list leaves it out.
          ...(lobbyCode ? { public: false, requestedCode: lobbyCode } : {}),
        },
        deck,
        hostingServer,
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn't open a game.");
    } finally {
      setBusy(false);
    }
  }, [deckName, hostingServer, matchType, assist, decklists, me, lobbyCode, format]);

  const join = useCallback((code: string, serverUrl: string) => {
    if (!deckName) return;
    const store = useMultiplayerStore.getState();
    if (store.hostingStatus !== "idle") store.cancelHosting();
    const launchDeck = captureLaunchDeck(deckName);
    clearWsSession();
    const gameId = crypto.randomUUID();
    saveActiveGame({ id: gameId, mode: "online", difficulty: "" });
    useGameStore.setState({ gameId });
    const q = new URLSearchParams({ mode: "join", code, server: serverUrl });
    navigate(`/game/${gameId}?${q}`, { replace: true, state: { launchDeck } });
  }, [deckName, navigate]);

  // Joining from the workspace lobby: the game and its settings are picked, so go straight in.
  const triedJoin = useRef(false);
  useEffect(() => {
    if (!joinCode || !deckReady || triedJoin.current) return;
    triedJoin.current = true;
    if (!hostingServer) setError("No game server is set up.");
    else join(joinCode, hostingServer);
  }, [joinCode, deckReady, hostingServer, join]);

  // Hosting a workspace lobby game: open it under its code as soon as the deck is here.
  useEffect(() => {
    if (!lobbyId || !deckReady || triedHost.current) return;
    triedHost.current = true;
    const store = useMultiplayerStore.getState();
    // An earlier game this browser hosted (it may have reconnected) is not this one: give it up.
    if (store.hostingStatus !== "idle" && store.hostGameCode !== lobbyCode) store.cancelHosting();
    if (useMultiplayerStore.getState().hostingStatus === "idle") void host();
  }, [lobbyId, lobbyCode, deckReady, host]);

  // While it waits, tell the workspace the game is still there; stop if the host opened another
  // game or closed this one in the workspace.
  const hostGameCode = useMultiplayerStore((s) => s.hostGameCode);
  useEffect(() => {
    // Only this game's own room, under its code, is announced to the workspace.
    if (!lobbyId || hostingStatus !== "waiting" || hostGameCode !== lobbyCode) return;
    let live = true;
    const check = async () => {
      const r = await lobbyCheckIn(lobbyId, "waiting");
      if (!live || !r) return;
      if (r.invite) setInvite(r.invite);
      if (r.status && r.status !== "open") {
        setLobbyClosed(true);
        useMultiplayerStore.getState().cancelHosting();
      }
    };
    void check();
    const timer = window.setInterval(() => void check(), LOBBY_CHECK_IN_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [lobbyId, lobbyCode, hostingStatus, hostGameCode]);

  // A teammate took the seat: say so where a host in another tab will notice, then tell the
  // workspace once the game starts so it leaves the lobby.
  useEffect(() => {
    if (!lobbyId) return;
    const before = document.title;
    return useMultiplayerStore.subscribe((state, prev) => {
      const seated = state.playerSlots.find((slot) => slot.kind.type === "JoinedHuman" && slot.name && slot.name !== me);
      const was = prev.playerSlots.find((slot) => slot.kind.type === "JoinedHuman" && slot.name && slot.name !== me);
      if (seated?.name && !was) {
        setJoiner(seated.name);
        document.title = `${seated.name} joined`;
        joinChime();
      }
      if (prev.hostingStatus === "waiting" && state.hostingStatus === "idle" && state.pendingGameRoute) {
        void lobbyCheckIn(lobbyId, "started", true, (seated ?? was)?.name ?? undefined);
        window.setTimeout(() => { document.title = before; }, 4000);
      }
    });
  }, [lobbyId, me]);

  useEffect(() => {
    if (!lobbyId || hostingStatus !== "waiting") return;
    const before = document.title;
    document.title = "Waiting for a teammate";
    return () => {
      if (document.title === "Waiting for a teammate") document.title = before;
    };
  }, [lobbyId, hostingStatus]);

  // Nobody waiting once the list has settled: open a game and wait for a teammate.
  useEffect(() => {
    if (!legacy || !deckReady || games == null || triedHost.current) return;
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
  }, [legacy, deckReady, games, hostingStatus, others.length, host]);

  const stopWaiting = () => {
    if (lobbyId) void lobbyCheckIn(lobbyId, "closed");
    useMultiplayerStore.getState().cancelHosting();
    if (lobbyId) setLobbyClosed(true);
  };
  const leave = () => {
    left.current = true;
    if (useMultiplayerStore.getState().hostingStatus !== "idle") stopWaiting();
    navigate("/setup");
  };
  const copyInvite = () => {
    if (!invite) return;
    void navigator.clipboard?.writeText(invite).then(() => setCopied(true), () => {});
  };

  const hosting = hostingStatus !== "idle";
  // What stopped this page's own game from opening, in the server's words (an illegal deck).
  const problem = error ?? (asked && !busy && !hosting && !lobbyClosed ? hostingFailure : null);
  let status: string;
  if (deckName == null) status = "No deck was picked.";
  else if (deckMissing && deckNameTakenLocally(deckName)) status = `You have another deck named ${deckName}, so the team's list can't load. Rename yours, then reload.`;
  else if (deckMissing && loadSavedDeck(deckName)) status = `This is an older list of ${deckName} than the one you picked. Reload the page to get it.`;
  else if (deckMissing) status = `${deckName} isn't in the team decks.`;
  else if (!deckReady) status = "Getting your deck…";
  else if (botMissing === "taken") status = `You have another deck named ${botName}, so the bot can't get the team's list. Rename yours, then reload.`;
  else if (botMissing === "older") status = `This browser has an older list of ${botName} than the one you picked for the bot. Reload the page to get it.`;
  else if (botMissing === "absent") status = `${botName} isn't in the team decks.`;
  else if (!botReady) status = "Getting the bot's deck…";
  else if (opponent !== "teammate") status = "Starting…";
  else if (joinCode) status = error ? "Couldn't join" : "Joining…";
  else if (lobbyClosed) status = "This game is closed";
  else if (joiner && hosting) status = `${joiner} joined`;
  else if (hostingStatus === "connecting" || busy) status = "Opening a game…";
  else if (hosting) status = "Waiting for a teammate";
  else if (lobbyId) status = triedHost.current ? "Couldn't open the game" : "Opening a game…";
  else if (others.length) status = others.length === 1 ? `${others[0].game.host_name} is waiting` : "Teammates are waiting";
  else status = "Looking for teammates…";

  return (
    <main className="tt tt-start">
      <div className="tt-start-box">
        <div className="tt-start-deck">
          {deckName ?? "No deck"} <span>· {matchType === "Bo3" ? "Best of three" : "One game"}{assist !== "Practice" && ` · table help ${ASSIST_LABEL[assist].toLowerCase()}`}</span>
        </div>
        <h1>{status}</h1>
        {gapLine(gaps) && <p className="tt-start-sub tt-start-gaps">{gapLine(gaps)}</p>}
        {hosting && hostingStatus === "waiting" && legacy && (
          <p className="tt-start-sub">Your teammate picks Play → Teammate in the workshop and lands here.</p>
        )}
        {lobbyId && hostingStatus === "waiting" && !joiner && (
          <>
            <p className="tt-start-sub">Your game is listed in the workshop under Play. Or send someone the link.</p>
            {invite && (
              <div className="tt-start-invite">
                <span>{invite.replace(/^https?:\/\//, "")}</span>
                <button type="button" className="tt-btn tt-quiet" onClick={copyInvite}>{copied ? "Copied" : "Copy link"}</button>
              </div>
            )}
          </>
        )}
        {lobbyClosed && (
          <p className="tt-start-sub">You opened another game or stopped this one. Host again from the workshop.</p>
        )}
        {lobbyId && !hosting && !lobbyClosed && triedHost.current && !busy && hostingStatus === "idle" && (
          <p className="tt-start-sub">Host again from the workshop.</p>
        )}
        {legacy && deckReady && others.length > 0 && (
          <ul className="tt-start-games">
            {others.map(({ game, source }) => (
              <li key={`${source.url}:${game.game_code}`}>
                <span className="grow">{game.room_name || game.host_name}</span>
                <span className="muted">{waited(game.created_at)}</span>
                <button type="button" className="tt-btn tt-go" onClick={() => join(game.game_code, source.url)}>
                  Join
                </button>
              </li>
            ))}
          </ul>
        )}
        {legacy && deckReady && others.length > 0 && assist !== "Practice" && (
          <p className="tt-start-sub">A game you join keeps its host's settings.</p>
        )}
        {legacy && deckReady && !hosting && !busy && others.length > 0 && (
          <button type="button" className="tt-btn tt-quiet" onClick={() => void host()}>
            Open my own game instead
          </button>
        )}
        {problem && <p className="tt-start-error">{problem}</p>}
        <div className="tt-start-foot">
          {hosting && !joiner && (
            <button type="button" className="tt-btn tt-quiet" onClick={stopWaiting}>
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
