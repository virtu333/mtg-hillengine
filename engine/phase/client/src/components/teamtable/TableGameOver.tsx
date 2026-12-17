import { useRef, useState } from "react";
import { useLocation, useNavigate, useSearchParams } from "react-router";

import type { GameState, PlayerId } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { loadActiveGame, saveActiveGame, useGameStore } from "../../stores/gameStore.ts";
import { teamWorkspaceUrl } from "../../stores/teamIdentity.ts";
import { GameNotes, gameNotesKey } from "./GameNotes.tsx";
import { canReport, ReportForm } from "./ReportProblem.tsx";

/** URL modes that play on our server (GamePage maps host and join to online). */
export function isServerGameMode(mode: string | null): boolean {
  return mode === "online" || mode === "host" || mode === "join";
}

/**
 * Games won by each side and the last game that was played, for the result
 * and its notes. A match forfeit raises the winner's engine score to 2, so
 * count the games played instead, as the workspace files them: finished games,
 * plus the game in progress for the forfeit winner. A forfeit between games
 * leaves the number of a game that never began, so the last game played is
 * the last finished one.
 */
export function matchResult(
  state: GameState,
  me: PlayerId,
): { mine: number; theirs: number; lastGame: { number: number; turns: number; lost: boolean } } {
  const score = state.match_score;
  const forfeit = state.match_forfeit_result;
  const gameNumber = state.game_number ?? 1;
  const winner = state.waiting_for?.type === "GameOver" ? state.waiting_for.data.winner : null;
  if (!forfeit) {
    return {
      mine: score ? (me === 0 ? score.p0_wins : score.p1_wins) : 0,
      theirs: score ? (me === 0 ? score.p1_wins : score.p0_wins) : 0,
      lastGame: { number: gameNumber, turns: state.turn_number, lost: winner != null && winner !== me },
    };
  }
  const games = state.match_games ?? [];
  const winners = games.map((g) => g.winner);
  const finished = games.find((g) => g.game_number === gameNumber);
  let lastGame = { number: gameNumber, turns: state.turn_number, lost: forfeit.winner !== me };
  if (forfeit.between_games) {
    const last = games[games.length - 1];
    lastGame = last
      ? { number: last.game_number, turns: last.turns, lost: last.winner != null && last.winner !== me }
      : { number: Math.max(1, gameNumber - 1), turns: state.turn_number, lost: false };
  } else if (finished) {
    lastGame = { number: finished.game_number, turns: finished.turns, lost: finished.winner != null && finished.winner !== me };
  } else {
    winners.push(forfeit.winner);
  }
  return {
    mine: winners.filter((w) => w === me).length,
    theirs: winners.filter((w) => w != null && w !== me).length,
    lastGame,
  };
}

/** A bot seat's difficulty and chosen deck (null: Random), as a bot game is launched with. */
export interface BotSeat {
  difficulty: string;
  deckId: string | null;
}

interface TableGameOverProps {
  opponent: PlayerId;
  opponentName: string;
}

/**
 * The end of a match on the table: who won and the score, notes on the last
 * game for the workspace, and the way out. "Look at the board" folds it into a
 * pill so the final board and the log stay reachable. Phase's results screen
 * stays off while the table is on (GamePage).
 */
export function TableGameOver({ opponentName }: TableGameOverProps) {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const gameState = useGameStore((s) => s.gameState);
  const me = usePlayerId();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const location = useLocation();
  const [folded, setFolded] = useState(false);
  const [reporting, setReporting] = useState(false);
  // Only a server game has a match the workspace will hear about: ?mode=host
  // and ?mode=join (teammate games) as well as ?mode=online. Kept from the
  // last render that had one: the session can be cleared once the game ends.
  const keyRef = useRef<string | null>(null);
  if (isServerGameMode(searchParams.get("mode"))) keyRef.current = gameNotesKey() ?? keyRef.current;
  const matchKey = keyRef.current;

  if (waitingFor?.type !== "GameOver" || !gameState) return null;

  const winner = waitingFor.data.winner;
  const won = winner === me;
  const score = gameState.match_score;
  const bo3 = gameState.match_config?.match_type === "Bo3" && score != null;
  const { mine, theirs, lastGame } = matchResult(gameState, me);
  const result = bo3 ? `${Math.max(mine, theirs)}–${Math.min(mine, theirs)}` : "";
  const forfeit = gameState.match_forfeit_result;

  // A conceded match names the concession, and the games as they were played
  // beside it: the winner of a conceded match may have lost every game.
  const title = winner == null
    ? bo3 ? `Match drawn ${mine}–${theirs}` : "Draw"
    : won
      ? bo3 && !forfeit ? `You won the match ${result}` : bo3 ? "You won the match" : "You won"
      : bo3 && !forfeit ? `${opponentName} won the match ${result}` : bo3 ? `${opponentName} won the match` : `${opponentName} won`;
  const who = forfeit?.forfeiting_player === me ? "You" : opponentName;
  const sub = forfeit
    ? `${who} ${forfeit.cause === "MatchConcede" ? "conceded" : "left"} · Games ${mine}–${theirs}`
    : `Game ${lastGame.number} · ${lastGame.turns} ${lastGame.turns === 1 ? "turn" : "turns"}`;

  const mode = searchParams.get("mode");
  const againstAi = mode === "ai";
  const playAgain = () => {
    const params = new URLSearchParams(searchParams);
    params.delete("code");
    params.delete("roomName");
    const nextId = crypto.randomUUID();
    const launched = location.state as { launchDeck?: unknown; aiSeats?: BotSeat[] } | null;
    // Against the bot, the rematch keeps each seat's chosen deck and difficulty; a Random seat
    // deals again. They come with this game's address, or from this game's saved meta: the saved
    // meta is shared by every tab, and another tab's bot game replaces it.
    const meta = loadActiveGame();
    const thisGame = meta?.mode === "ai" && meta.id === useGameStore.getState().gameId ? meta : null;
    const aiSeats = launched?.aiSeats ?? thisGame?.aiSeats?.map((seat) => ({ difficulty: seat.difficulty, deckId: seat.deckId ?? null }));
    if (againstAi && aiSeats?.length) {
      saveActiveGame({
        id: nextId,
        mode: "ai",
        difficulty: aiSeats[0].difficulty,
        formatConfig: thisGame?.formatConfig ?? gameState.format_config,
        aiSeats,
      });
    }
    // The rematch plays the deck this game was launched with, not whatever deck another tab made active since.
    navigate(`/game/${nextId}?${params.toString()}`, {
      state: { formatConfig: gameState.format_config, launchDeck: launched?.launchDeck, ...(againstAi && aiSeats?.length ? { aiSeats } : {}) },
    });
  };
  const leave = () => {
    // Team builds: back to the workspace the player came from.
    const workspace = teamWorkspaceUrl();
    if (workspace) window.location.assign(workspace);
    else navigate(againstAi ? "/" : "/?view=lobby");
  };

  if (folded) {
    return (
      <div style={{ position: "absolute", top: 16, left: 0, right: 0, display: "flex", justifyContent: "center", zIndex: 34 }}>
        <button type="button" className="tt-pill on" onClick={() => setFolded(false)}>
          {title} · Show result
        </button>
      </div>
    );
  }

  return (
    <div className="tt-scrim" role="dialog" aria-label={title}>
      <div className="tt-over">
        <div className="tt-over-head">
          <span className="tt-over-title">{title}</span>
          <span className="tt-dig-sub">{sub}</span>
        </div>
        {matchKey && <GameNotes matchKey={matchKey} game={lastGame.number} lost={lastGame.lost} />}
        {reporting && <ReportForm viewer={me} matchKey={matchKey} onClose={() => setReporting(false)} />}
        <div className="tt-over-actions">
          {canReport() && !reporting && (
            <button type="button" className="tt-link" onClick={() => setReporting(true)}>
              Report a problem
            </button>
          )}
          <button type="button" className="tt-btn tt-quiet" onClick={() => setFolded(true)}>
            Look at the board
          </button>
          {againstAi && (
            <button type="button" className="tt-btn tt-quiet" onClick={playAgain}>
              Play again
            </button>
          )}
          <button type="button" className="tt-btn tt-go" onClick={leave}>
            Leave
          </button>
        </div>
      </div>
    </div>
  );
}
