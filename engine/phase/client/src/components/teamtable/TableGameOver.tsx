import { useRef, useState } from "react";
import { useNavigate, useSearchParams } from "react-router";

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
 * Games won by each side. A match forfeit raises the winner's engine score to
 * 2, so count the games played instead, as the workspace files them: finished
 * games, plus the game in progress for the forfeit winner.
 */
export function playedScore(state: GameState, me: PlayerId): { mine: number; theirs: number } {
  const score = state.match_score;
  const forfeit = state.match_forfeit_result;
  if (!forfeit) {
    return {
      mine: score ? (me === 0 ? score.p0_wins : score.p1_wins) : 0,
      theirs: score ? (me === 0 ? score.p1_wins : score.p0_wins) : 0,
    };
  }
  const winners = (state.match_games ?? []).map((g) => g.winner);
  const gameNumber = state.game_number ?? 1;
  const recorded = (state.match_games ?? []).some((g) => g.game_number === gameNumber);
  if (!forfeit.between_games && !recorded) winners.push(forfeit.winner);
  return {
    mine: winners.filter((w) => w === me).length,
    theirs: winners.filter((w) => w != null && w !== me).length,
  };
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
export function TableGameOver({ opponent, opponentName }: TableGameOverProps) {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const gameState = useGameStore((s) => s.gameState);
  const me = usePlayerId();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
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
  const lost = winner === opponent;
  const score = gameState.match_score;
  const bo3 = gameState.match_config?.match_type === "Bo3" && score != null;
  const { mine, theirs } = playedScore(gameState, me);
  const result = bo3 ? `${Math.max(mine, theirs)}–${Math.min(mine, theirs)}` : "";
  const forfeit = gameState.match_forfeit_result;

  const title = winner == null
    ? bo3 ? `Match drawn ${mine}–${theirs}` : "Draw"
    : won
      ? bo3 ? `You won the match ${result}` : "You won"
      : bo3 ? `${opponentName} won the match ${result}` : `${opponentName} won`;
  const turns = gameState.turn_number;
  const forfeitNote = !forfeit
    ? ""
    : forfeit.cause === "MatchConcede"
      ? forfeit.forfeiting_player === me ? " · You conceded" : ` · ${opponentName} conceded`
      : forfeit.forfeiting_player === me ? " · You left" : ` · ${opponentName} left`;
  const sub = `Game ${gameState.game_number ?? 1} · ${turns} ${turns === 1 ? "turn" : "turns"}${forfeitNote}`;

  const mode = searchParams.get("mode");
  const againstAi = mode === "ai";
  const playAgain = () => {
    const params = new URLSearchParams(searchParams);
    params.delete("code");
    params.delete("roomName");
    const nextId = crypto.randomUUID();
    // Against the bot, the rematch keeps each seat's chosen deck; a Random seat deals again.
    const meta = loadActiveGame();
    if (againstAi && meta?.mode === "ai" && meta.aiSeats?.length) {
      saveActiveGame({
        id: nextId,
        mode: "ai",
        difficulty: meta.difficulty,
        formatConfig: meta.formatConfig ?? gameState.format_config,
        aiSeats: meta.aiSeats.map((seat) => ({ difficulty: seat.difficulty, deckId: seat.deckId ?? null })),
      });
    }
    navigate(`/game/${nextId}?${params.toString()}`, { state: { formatConfig: gameState.format_config } });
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
        {matchKey && <GameNotes matchKey={matchKey} game={gameState.game_number ?? 1} lost={lost} />}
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
