import { useEffect, useState } from "react";

import type { GameAction, ObjectId, PlayerId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { MulliganNoteField } from "./MulliganNotes.tsx";
import { useOpeningHandCapture } from "./openingHand.ts";
import { TableCard } from "./TableCard.tsx";
import { usePromptClickGuard } from "./promptClick.ts";

interface OpeningPromptProps {
  opponent: PlayerId;
  opponentName: string;
  /** The starting-player roll is still on screen; wait for it. */
  hold: boolean;
}

/**
 * The start of a game on the table: who plays first (game 1, and after
 * sideboarding for later games), the opening hand with
 * Keep and Mulligan, and choosing cards to put on the bottom. Phase's own
 * prompts for these stay off while the table is on (GamePage).
 */
export function OpeningPrompt({ opponent, opponentName, hold }: OpeningPromptProps) {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const me = usePlayerId();
  // The player's own opening hand goes to the workspace's mulligan trainer (team games only).
  useOpeningHandCapture();
  // The mulligan note box has focus: it outlasts the opening until the player leaves it.
  const [typing, setTyping] = useState(false);
  const linger = typing ? <OpeningShell linger onTyping={setTyping} /> : null;
  if (hold || !waitingFor) return linger;

  switch (waitingFor.type) {
    case "ChooseStartingPlayer": {
      if (waitingFor.data.player !== me) return <Waiting text={`${opponentName} is choosing who plays first`} />;
      const other = waitingFor.data.candidates.find((p) => p !== me) ?? opponent;
      return (
        <div className="tt-scrim" role="dialog" aria-label="Who plays first">
          <div className="tt-dig">
            <span className="tt-dig-title" style={{ fontSize: 22 }}>You choose who plays first</span>
            <div style={{ display: "flex", gap: 12 }}>
              <Send className="tt-go" action={{ type: "ChooseStartingPlayer", data: { player: me } }}>Play first</Send>
              <Send className="tt-quiet" action={{ type: "ChooseStartingPlayer", data: { player: other } }}>Draw first</Send>
            </div>
          </div>
        </div>
      );
    }
    case "BetweenGamesChoosePlayDraw": {
      // After sideboarding, the loser of the last game picks play or draw,
      // the same way game 1 starts.
      const game = waitingFor.data.game_number;
      if (waitingFor.data.player !== me) return <Waiting text={`${opponentName} is choosing who plays first in game ${game}`} />;
      return (
        <div className="tt-scrim" role="dialog" aria-label="Who plays first">
          <div className="tt-dig">
            <span className="tt-dig-title" style={{ fontSize: 22 }}>Game {game}: play or draw?</span>
            <div style={{ display: "flex", gap: 12 }}>
              <Send className="tt-go" action={{ type: "ChoosePlayDraw", data: { play_first: true } }}>Play first</Send>
              <Send className="tt-quiet" action={{ type: "ChoosePlayDraw", data: { play_first: false } }}>Draw first</Send>
            </div>
          </div>
        </div>
      );
    }
    case "MulliganDecision": {
      const entry = waitingFor.data.pending.find((e) => e.player === me);
      // Mulligans are simultaneous: what the opponent did stays hidden until you've kept.
      const oppLine = "";
      if (!entry) return <OpeningShell dim onTyping={setTyping}><WaitingTitle text={`Waiting for ${opponentName}`} /></OpeningShell>;
      if (entry.phase.type === "BottomCards") {
        const excluded = entry.phase.then.type === "UseSerumPowder" ? entry.phase.then.object_id : undefined;
        return <OpeningShell onTyping={setTyping}><BottomCards count={entry.phase.count} excluded={excluded} oppLine={oppLine} /></OpeningShell>;
      }
      return (
        <OpeningShell onTyping={setTyping}>
          <KeepOrMulligan mulliganCount={entry.mulligan_count} freeFirst={waitingFor.data.free_first_mulligan} oppLine={oppLine} />
        </OpeningShell>
      );
    }
    case "OpeningHandBottomCards": {
      const entry = waitingFor.data.pending.find((e) => e.player === me);
      if (!entry) return <OpeningShell dim onTyping={setTyping}><WaitingTitle text={`Waiting for ${opponentName}`} /></OpeningShell>;
      return <OpeningShell onTyping={setTyping}><BottomCards count={entry.count} oppLine="" /></OpeningShell>;
    }
    default:
      return linger;
  }
}

/**
 * The screens of the mulligans (each seven, the cards to put on the bottom, the wait for the
 * opponent) share one backdrop and one mulligan note box, so the box keeps its text and focus
 * when the screen changes, the opponent's choices included. When the opening ends while the
 * player is typing, the box stays (`linger`) until they leave it: keys must not fall through to
 * the table's shortcuts mid-word.
 */
function OpeningShell({ children, dim = false, linger = false, onTyping }: {
  children?: React.ReactNode;
  dim?: boolean;
  linger?: boolean;
  onTyping: (typing: boolean) => void;
}) {
  return (
    <div
      className={linger ? "tt-opening-linger" : "tt-scrim tt-opening"}
      style={dim && !linger ? { background: "rgba(8, 12, 10, 0.45)" } : undefined}
    >
      {linger ? null : children}
      <MulliganNoteField onTyping={onTyping} />
    </div>
  );
}

function WaitingTitle({ text }: { text: string }) {
  return <span className="tt-dig-title">{text}</span>;
}

function Waiting({ text }: { text: string }) {
  return (
    <div className="tt-scrim" style={{ background: "rgba(8, 12, 10, 0.45)" }}>
      <span className="tt-dig-title">{text}</span>
    </div>
  );
}

/**
 * Mulligans and bottom cards are answered by both players at once: only our
 * own part of the prompt restarts the click wait, not the opponent's answer.
 */
function useOwnPromptKey(): string | undefined {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const me = usePlayerId();
  if (waitingFor?.type !== "MulliganDecision" && waitingFor?.type !== "OpeningHandBottomCards") return undefined;
  const pending: { player: PlayerId }[] = waitingFor.data.pending;
  return `${waitingFor.type}:${JSON.stringify(pending.find((e) => e.player === me) ?? null)}`;
}

function Send({ action, className, children }: { action: GameAction; className: string; children: React.ReactNode }) {
  const [sent, setSent] = useState(false);
  // The second click of a double-click on Mulligan would land on the next hand.
  const fresh = usePromptClickGuard(useOwnPromptKey());
  return (
    <button
      type="button"
      className={`tt-btn ${className}`}
      disabled={sent}
      onClick={(event) => {
        if (!fresh(event)) return;
        setSent(true);
        void dispatchAction(action).finally(() => setSent(false));
      }}
    >
      {children}
    </button>
  );
}

function usePlayDrawLine(): string {
  const playDraw = useGameStore((s) => s.gameState?.derived?.viewer_play_draw);
  if (playDraw === "OnThePlay") return "You're on the play";
  if (playDraw === "OnTheDraw") return "You're on the draw";
  return "";
}

function KeepOrMulligan({ mulliganCount, freeFirst, oppLine }: { mulliganCount: number; freeFirst: boolean; oppLine: string }) {
  const me = usePlayerId();
  const hand = useGameStore((s) => s.gameState?.players[me]?.hand);
  const objects = useGameStore((s) => s.gameState?.objects);
  const legalActions = useGameStore((s) => s.legalActions);
  const playDraw = usePlayDrawLine();
  if (!hand || !objects) return null;

  // Same reading Phase's prompt uses (CR 103.5 + 103.5c): on keep you bottom
  // one card per mulligan, less a free first one.
  const bottomOnKeep = Math.max(0, mulliganCount - (freeFirst ? 1 : 0));
  const nextFree = freeFirst && mulliganCount === 0;
  const title = mulliganCount === 0 ? "Opening hand" : `Mulligan to ${Math.max(0, hand.length - bottomOnKeep)}`;
  // Rare extras the engine offers (Serum Powder, free reveals) get a button each.
  const extras: { label: string; action: GameAction }[] = [];
  for (const a of legalActions) {
    if (a.type !== "MulliganDecision") continue;
    if (a.data.choice.type === "UseSerumPowder") {
      const oid = a.data.choice.data.object_id;
      extras.push({ label: `Use ${objects[oid]?.name ?? "Serum Powder"}`, action: a });
    } else if (a.data.choice.type === "FreeReveal") {
      extras.push({ label: "Reveal for a free mulligan", action: a });
    }
  }

  return (
    <div className="tt-dig" role="dialog" aria-label={title}>
      <span className="tt-dig-title">{title}</span>
      {playDraw && <span className="tt-dig-sub">{playDraw}</span>}
      <div className="tt-dig-cards" style={{ gap: 12 }}>
        {hand.map((id) => {
          const obj = objects[id];
          return obj ? <TableCard key={id} obj={obj} size="lg" faceSize="large" bare /> : null;
        })}
      </div>
      <div style={{ display: "flex", gap: 12 }}>
        {extras.map((x) => (
          <Send key={x.label} className="tt-quiet" action={x.action}>{x.label}</Send>
        ))}
        <Send className="tt-quiet" action={{ type: "MulliganDecision", data: { choice: { type: "Mulligan" } } }}>
          {nextFree ? "Free mulligan" : "Mulligan"}
        </Send>
        <Send className="tt-go" action={{ type: "MulliganDecision", data: { choice: { type: "Keep" } } }}>
          Keep
        </Send>
      </div>
      {oppLine && <span className="tt-dig-sub">{oppLine}</span>}
    </div>
  );
}

function BottomCards({ count, excluded, oppLine }: { count: number; excluded?: ObjectId; oppLine: string }) {
  const me = usePlayerId();
  const hand = useGameStore((s) => s.gameState?.players[me]?.hand);
  const objects = useGameStore((s) => s.gameState?.objects);
  const [bottom, setBottom] = useState<ObjectId[]>([]);
  const [sent, setSent] = useState(false);
  const fresh = usePromptClickGuard(useOwnPromptKey());
  const handKey = hand?.join(",") ?? "";
  useEffect(() => {
    setBottom([]);
    setSent(false);
  }, [handKey, count]);
  if (!hand || !objects) return null;

  const toggle = (id: ObjectId) => {
    if (id === excluded) return;
    if (bottom.includes(id)) setBottom(bottom.filter((b) => b !== id));
    else if (bottom.length < count) setBottom([...bottom, id]);
    // With one to choose, a new click moves the choice; with more, a full
    // pick list never drops a card the player chose.
    else if (count === 1) setBottom([id]);
  };
  const ready = bottom.length === count;
  const done = (event: { detail: number }) => {
    if (!ready || sent || !fresh(event)) return;
    setSent(true);
    void dispatchAction({ type: "SelectCards", data: { cards: bottom } }).finally(() => setSent(false));
  };
  const title = `Put ${count} on the bottom`;

  return (
    <div className="tt-dig" role="dialog" aria-label={title}>
      <span className="tt-dig-title">{title}</span>
      <div className="tt-dig-cards" style={{ gap: 12 }}>
        {hand.map((id) => {
          const obj = objects[id];
          if (!obj) return null;
          const down = bottom.includes(id);
          return (
            <div key={id} className="tt-dig-card">
              <TableCard
                obj={obj}
                size="lg"
                faceSize="large"
                bare
                marks={down ? ["down", "dim"] : id === excluded ? ["dim"] : []}
                onClick={() => toggle(id)}
              />
              <span className="tt-dig-pos" style={{ marginTop: 18 }}>{down ? "Bottom" : ""}</span>
            </div>
          );
        })}
      </div>
      <button type="button" className={`tt-btn ${ready ? "tt-go" : "tt-idle"}`} disabled={!ready || sent} onClick={done}>
        Done
      </button>
      {oppLine && <span className="tt-dig-sub">{oppLine}</span>}
    </div>
  );
}
