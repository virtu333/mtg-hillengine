import { useRef, useState } from "react";
import { useNavigate, useSearchParams } from "react-router";

import type { PlayerId } from "../../adapter/types.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { loadActiveGame, saveActiveGame, useGameStore } from "../../stores/gameStore.ts";
import { GameNotes, gameNotesKey } from "./GameNotes.tsx";
import { canReport, ReportForm } from "./ReportProblem.tsx";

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
  // Only a server game has a match the workspace will hear about. Kept from the
  // last render that had one: the session can be cleared once the game ends.
  const keyRef = useRef<string | null>(null);
  if (searchParams.get("mode") === "online") keyRef.current = gameNotesKey() ?? keyRef.current;
  const matchKey = keyRef.current;

  if (waitingFor?.type !== "GameOver" || !gameState) return null;

  const winner = waitingFor.data.winner;
  const won = winner === me;
  const lost = winner === opponent;
  const score = gameState.match_score;
  const bo3 = gameState.match_config?.match_type === "Bo3" && score != null;
  const mine = score ? (me === 0 ? score.p0_wins : score.p1_wins) : 0;
  const theirs = score ? (me === 0 ? score.p1_wins : score.p0_wins) : 0;
  const result = bo3 ? `${Math.max(mine, theirs)}–${Math.min(mine, theirs)}` : "";

  const title = winner == null
    ? bo3 ? `Match drawn ${mine}–${theirs}` : "Draw"
    : won
      ? bo3 ? `You won the match ${result}` : "You won"
      : bo3 ? `${opponentName} won the match ${result}` : `${opponentName} won`;
  const turns = gameState.turn_number;
  const sub = `Game ${gameState.game_number ?? 1} · ${turns} ${turns === 1 ? "turn" : "turns"}`;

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
  const leave = () => navigate(againstAi ? "/" : "/?view=lobby");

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
