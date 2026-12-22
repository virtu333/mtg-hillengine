import "./teamTable.css";
import "./proto/proto.css";

import { type CSSProperties, useEffect, useLayoutEffect, useRef, useState } from "react";

import type { AssistMode, PlayerId } from "../../adapter/types.ts";
import { useAssist } from "../../config/assist.ts";
import { usePerspectivePlayerId } from "../../hooks/usePlayerId.ts";
import { useStateDisplay } from "../../hooks/useStateDisplay.ts";
import { undoLastAction } from "../../game/dispatch.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { getPlayerDisplayName, useMultiplayerStore } from "../../stores/multiplayerStore.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";
import { useUiStore } from "../../stores/uiStore.ts";
import { getBoardOpponentIds } from "../../viewmodel/gameStateView.ts";
import { knownCardsToDraw, knownPileCards } from "../../viewmodel/knownCards.ts";
import { ActionCorner, useFullControlPerTurn } from "./ActionCorner.tsx";
import { BattlefieldSide } from "./Battlefield.tsx";
import { useTableCombat } from "./Combat.tsx";
import { EventLine } from "./EventLine.tsx";
import { CardDetail } from "./CardDetail.tsx";
import { Hand, HandDropZone, OpponentHand } from "./Hand.tsx";
import { RevealReceipt } from "./RevealReceipt.tsx";
import { LibraryPrompt } from "./LibraryPrompt.tsx";
import { BoardBackdrop } from "./board/BoardBackdrop.tsx";
import { boardById } from "./board/boards.ts";
import { useBoardPrefs } from "./board/boardPrefs.ts";
import { useMotionLevel } from "./motion/prefs.ts";
import { TableMotion } from "./motion/TableMotion.tsx";
import { OpeningPrompt } from "./OpeningPrompt.tsx";
import { useOpeningHidesOthers } from "./openingConceal.ts";
import { SearchPrompt } from "./SearchPrompt.tsx";
import { TableGameOver } from "./TableGameOver.tsx";
import { TableSettings } from "./TableSettings.tsx";
import { TableSideboard } from "./TableSideboard.tsx";
import { KeysSheet } from "./KeysSheet.tsx";
import { Peek } from "./Peek.tsx";
import { Piles, Plate, type ZoneName } from "./Plates.tsx";
import { canReport, ReportForm } from "./ReportProblem.tsx";
import { StackColumn } from "./StackColumn.tsx";
import { LOOK, lookClass } from "./look.ts";
import { Lanes } from "./proto/Proto.tsx";
import { StepStrip, StopsEditor, TurnBanner, TurnLine } from "./StepStrip.tsx";
import { useTableStore } from "./tableStore.ts";
import { isOutsidePlay } from "./passPress.ts";
import { takebackLabel } from "./takeback.ts";
import { StuckPrompt } from "./StuckPrompt.tsx";
import { READ_RAIL_W, ReadRail } from "./read/ReadRail.tsx";
import { useReadStore } from "./read/readStore.ts";
import { useReadTracking } from "./read/useReadTracking.ts";

/** The boards were drawn at 1440×900; the table scales to fit and widens on wide screens. */
const DESIGN_W = 1440;
const DESIGN_H = 900;
const MIN_W = 1280;
/** Space kept clear on each side of the battlefield rows: plates and peek on the left, stack on the right. */
const SIDE = 290;

function useStage(ref: React.RefObject<HTMLDivElement | null>, rail = 0) {
  const [box, setBox] = useState({ w: 1440, h: 900 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setBox({ w: el.clientWidth, h: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
  // Fit the height; if that would make the stage narrower than MIN_W, fit the width.
  // An open side panel (`rail` design pixels) takes its width from the stage, and
  // the table shrinks rather than get narrower than it was drawn: below that the
  // step strip runs into the event line.
  const minW = rail > 0 ? DESIGN_W : MIN_W;
  // A container not laid out yet (a background tab) measures 0×0: draw at design size until it is.
  const w = box.w > 0 ? box.w : DESIGN_W;
  const h = box.h > 0 ? box.h : DESIGN_H;
  let scale = h / DESIGN_H;
  if (w / scale - rail < minW) scale = w / (minW + rail);
  return { scale, width: w / scale - rail, height: h / scale };
}

const LOG_DEFAULT_KEY = "phase-team-table-log-default";

/**
 * Phase opens the log beside the board unless the player closed it. The
 * table keeps it closed until asked for, once: after that, the player's own
 * open/closed choice is remembered as usual.
 */
function useLogClosedByDefault(): void {
  useEffect(() => {
    try {
      if (localStorage.getItem(LOG_DEFAULT_KEY)) return;
      localStorage.setItem(LOG_DEFAULT_KEY, "closed");
    } catch {
      return;
    }
    usePreferencesStore.getState().setLogPanelLastChoice("closed");
    useUiStore.getState().setLogPanelOpen(false);
  }, []);
}

/** The ⋯ menu's first line in a match that isn't plain practice. */
const ASSIST_NOTE: Record<Exclude<AssistMode, "Practice">, string> = {
  Rehearsal: "Table help off: no takebacks or aids",
  Review: "Study match: not counted",
};

export interface TeamTableProps {
  onViewZone: (zone: ZoneName, playerId: PlayerId, launcher: HTMLButtonElement) => void;
  onConcede?: () => void;
  onRequestTakeback?: () => void;
  /** The starting-player roll is still on screen; the opening prompts wait for it. */
  holdOpening?: boolean;
}

/**
 * The team table: the redesigned board for team Standard matches. It draws
 * the board, hand, stack and pass controls; every prompt it doesn't draw yet
 * is answered in Phase's own dialogs, which GamePage keeps mounted above it.
 */
export function TeamTable({ onViewZone, onConcede, onRequestTakeback, holdOpening = false }: TeamTableProps) {
  const ref = useRef<HTMLDivElement>(null);
  const gameState = useGameStore((s) => s.gameState);
  const me = usePerspectivePlayerId();
  const { mode: assist, features: assistFeatures } = useAssist();
  const readOn = assistFeatures.readPanel;
  // Nothing to read before the game starts, and the rail's counts would show the
  // opponent's mulligans to a player still deciding (openingConceal.ts).
  const openingHidden = useOpeningHidesOthers();
  const readOpen = useReadStore((s) => s.open) && readOn && !openingHidden;
  const setReadOpen = useReadStore((s) => s.setOpen);
  const rail = readOpen ? READ_RAIL_W : 0;
  const stage = useStage(ref, rail);
  const display = useStateDisplay();
  const openPanel = useTableStore((s) => s.openPanel);
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const resetTable = useTableStore((s) => s.reset);
  const toggleLog = useUiStore((s) => s.toggleLogPanel);
  const board = boardById(useBoardPrefs((s) => s.board));
  useFullControlPerTurn();
  useLogClosedByDefault();
  // Lets the table's stylesheet dress Phase's prompts that draw outside it.
  useEffect(() => {
    document.documentElement.setAttribute("data-team-table", "");
    if (LOOK.has("log")) document.documentElement.classList.add("look-log");
    return () => document.documentElement.removeAttribute("data-team-table");
  }, []);
  const combat = useTableCombat();
  useEffect(() => resetTable, [resetTable]);

  // Z and the Take back button: ask the opponent for a takeback where the
  // game supports it, else undo (a game on this device). Neither where table
  // help is off.
  const setTakeback = useTableStore((s) => s.setTakeback);
  const takebacks = assistFeatures.takebacks;
  const gameOver = useGameStore((s) => s.waitingFor?.type === "GameOver");
  useEffect(() => {
    if (gameOver) return;
    setTakeback(
      onRequestTakeback
        ? { kind: "ask", run: onRequestTakeback }
        : takebacks ? { kind: "undo", run: () => void undoLastAction() } : null,
    );
    return () => setTakeback(null);
  }, [onRequestTakeback, takebacks, setTakeback, gameOver]);
  const takeback = useTableStore((s) => s.takeback);

  // Escape closes whatever small panel is open, and only that: it is caught
  // before the game's own shortcuts, which would also cancel a cast or an
  // armed pass.
  useEffect(() => {
    if (!openPanel) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      // One Esc does one thing: the other table Esc handlers skip a handled key.
      e.preventDefault();
      e.stopPropagation();
      setOpenPanel(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [openPanel, setOpenPanel]);

  // A press anywhere outside the open panel closes it, on cards and rows too.
  // A panel's own toggle button opens and closes it itself. On a button the
  // panel closes after the button's own click: a toggle without aria-expanded
  // (the Stops pill) has to find its panel still open, or it reopens it, and
  // a button that opened another panel keeps that one.
  useEffect(() => {
    if (!openPanel) return;
    const outside = (e: Event) => {
      const target = e.target as Element | null;
      return !target?.closest(".tt-menu, .tt-sheet, [aria-expanded]");
    };
    const onButton = (e: Event) => (e.target as Element | null)?.closest("button") != null;
    const onDown = (e: PointerEvent) => {
      if (outside(e) && !onButton(e)) setOpenPanel(null);
    };
    const onClick = (e: MouseEvent) => {
      if (!outside(e) || !onButton(e)) return;
      const panel = useTableStore.getState().openPanel;
      window.setTimeout(() => {
        if (useTableStore.getState().openPanel === panel) setOpenPanel(null);
      }, 0);
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("click", onClick, true);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("click", onClick, true);
    };
  }, [openPanel, setOpenPanel]);

  // "!" opens the problem report, wherever the pointer is. Not while typing.
  // Checked per press: the profile that allows reports can arrive after the table mounts.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "!" || e.ctrlKey || e.metaKey || e.altKey || !canReport()) return;
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable)) return;
      e.preventDefault();
      e.stopPropagation();
      setOpenPanel("report");
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [setOpenPanel]);

  // "R" opens and closes the read panel. Not while typing.
  useEffect(() => {
    if (!readOn) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.key !== "r" && e.key !== "R") || e.ctrlKey || e.metaKey || e.altKey) return;
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable)) return;
      e.preventDefault();
      e.stopPropagation();
      setReadOpen(!useReadStore.getState().open);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [readOn, setReadOpen]);

  const opponent = getBoardOpponentIds(gameState, me)[0] ?? (me === 0 ? 1 : 0);
  // Subscribe so names arriving from the server redraw the plates.
  useMultiplayerStore((s) => s.playerNames);
  const myName = useMultiplayerStore.getState().playerNames.get(me) ?? teamProfileName() ?? "You";
  const oppName = getPlayerDisplayName(opponent, me, "seat");
  const nameOf = (p: PlayerId) => (p === me ? "You" : getPlayerDisplayName(p, me, "seat"));
  useReadTracking({ opponent, me, active: nameOf, enabled: readOn });
  const myTurn = gameState?.active_player === me;
  const turnLabel = gameState
    ? `${myTurn ? "Your" : `${oppName}'s`} turn ${gameState.turn_number}`
    : "";
  const oppHand = gameState?.players[opponent]?.hand.length ?? 0;
  const oppKnown = knownCardsToDraw(knownPileCards(gameState, opponent, "hand"), assistFeatures.knownCards).length;
  const score = gameState?.match_score;
  const gameNumber = gameState?.game_number ?? 1;
  const scoreLine = (() => {
    if (!score || gameState?.match_config?.match_type !== "Bo3") return "";
    const mine = me === 0 ? score.p0_wins : score.p1_wins;
    const theirs = me === 0 ? score.p1_wins : score.p0_wins;
    const lead = mine === theirs ? `${mine}–${theirs}` : mine > theirs ? `You lead ${mine}–${theirs}` : `${oppName} leads ${theirs}–${mine}`;
    return `Game ${gameNumber} · ${lead}`;
  })();
  const motionLevel = useMotionLevel();
  const acting = display.actors;

  if (!gameState) return <div ref={ref} className="tt" data-board={board.id} style={board.vars as CSSProperties} />;

  return (
    // Card-state effects (a leaving card's glint, a hexproof sheen) hold still below full motion.
    <div ref={ref} className={`tt${lookClass}`} data-team-table="" data-motion={motionLevel} data-board={board.id} style={board.vars as CSSProperties}>
      <BoardBackdrop board={board.id} scale={stage.scale} stageLeft={rail * stage.scale} stageWidth={stage.width * stage.scale} />
      {readOpen && (
        <div className="tt-read-dock" style={{ height: stage.height, transform: `scale(${stage.scale})` }}>
          <ReadRail opponent={opponent} me={me} oppName={oppName} height={stage.height} />
        </div>
      )}
      <div
        className="tt-stage"
        style={{ left: rail * stage.scale, width: stage.width, height: stage.height, transform: `scale(${stage.scale})` }}
        onClick={(e) => {
          // A click on the bare table puts a picked-up card back. Open panels
          // close on any press outside them (the listener above).
          if (e.target === e.currentTarget && useTableStore.getState().liftedId != null) useTableStore.getState().lift(null);
        }}
        // Right-click on the bare table opens the passing menu at the pointer
        // (MTGO's right-click for F6). A card's own right-click opens its text.
        onContextMenu={(e) => {
          if (e.defaultPrevented || (e.target as Element).closest("button, a, input, select, textarea, [role='dialog'], [role='menu'], [data-object-id]")) return;
          // Mulligans, sideboarding and the end of the game have no passing.
          if (isOutsidePlay(gameState.waiting_for)) return;
          e.preventDefault();
          // In place of Phase's own board menu (backgrounds), which listens further up.
          e.stopPropagation();
          const box = e.currentTarget.getBoundingClientRect();
          const x = (e.clientX - box.left) / stage.scale;
          const y = (e.clientY - box.top) / stage.scale;
          // Kept on the table: the menu is about 320 wide and 300 tall.
          useTableStore.getState().openMenuAt({
            left: Math.max(8, Math.min(x, stage.width - 328)),
            top: Math.max(8, Math.min(y, stage.height - 308)),
          });
        }}
      >
        <OpponentHand playerId={opponent} onRead={readOn && !openingHidden ? () => setReadOpen(!readOpen) : undefined} />
        <Plate playerId={opponent} name={oppName} sub={oppKnown > 0 ? `Hand ${oppHand} · ${oppKnown} known` : `Hand ${oppHand}`} top={16} near={false} hasPriority={acting.includes(opponent)} turn={gameState.active_player === opponent} />
        <Piles playerId={opponent} whose={`${oppName}'s`} top={92} onView={onViewZone} />
        <BattlefieldSide playerId={opponent} near={false} stageWidth={stage.width} sideInset={SIDE} />

        {LOOK.has("board") && <><div className="tt-seam" style={{ left: SIDE - 20, right: SIDE - 20 }} /><Lanes /></>}
        <EventLine viewer={me} top={360} />
        <RevealReceipt viewer={me} top={404} />
        <TurnLine label={turnLabel} myTurn={myTurn} top={318} />
        <StepStrip myTurn={myTurn} opponentName={oppName} top={LOOK.has("board") ? 8 : 348} left={LOOK.has("board") ? (stage.width < 1400 ? 290 : 200) : SIDE} right={LOOK.has("board") ? (stage.width < 1400 ? 130 : 200) : SIDE} />
        <TurnBanner turn={gameState.turn_number} label={turnLabel} top={286} />

        <BattlefieldSide playerId={me} near stageWidth={stage.width} sideInset={SIDE} />
        <Piles playerId={me} whose="Your" top={716} onView={onViewZone} />
        <Plate playerId={me} name={myName} sub={scoreLine} top={816} near hasPriority={acting.includes(me)} turn={myTurn} />

        <StackColumn top={150} nameOf={nameOf} />
        <Hand playerId={me} stageWidth={stage.width} top={722} />
        <ActionCorner opponentName={oppName} combat={combat.prompt} />
        <StuckPrompt />
        {combat.prompt && (
          <div style={{ position: "absolute", top: LOOK.has("board") ? 673 : 684, left: SIDE, right: SIDE, display: "flex", justifyContent: "center", pointerEvents: "none", zIndex: 15 }}>
            <div className="tt-prompt" style={{ paddingRight: 16 }}>
              {combat.prompt.prompt}
              {combat.prompt.preview && <span style={{ color: "var(--tt-muted)", fontWeight: 400 }}>· {combat.prompt.preview}</span>}
            </div>
          </div>
        )}
        <Peek top={170} />
        <HandDropZone top={176} left={SIDE} right={SIDE} height={500} />
        <CardDetail />

        <div style={{ position: "absolute", top: 16, right: 28, display: "flex", gap: 8, zIndex: 20 }}>
          <button type="button" className="tt-pill" onClick={toggleLog}>
            Log
          </button>
          <button
            type="button"
            className="tt-pill"
            aria-label="Game menu"
            aria-expanded={openPanel === "more"}
            onClick={() => setOpenPanel(openPanel === "more" ? null : "more")}
          >
            ⋯
          </button>
        </div>
        {openPanel === "more" && (
          <div className="tt-menu" style={{ top: 60, right: 28 }} role="menu">
            {assist !== "Practice" && <div className="tt-mi-note">{ASSIST_NOTE[assist]}</div>}
            {readOn && (
              <button type="button" role="menuitem" className="tt-mi" title="Mark the cards you think they hold" onClick={() => { setOpenPanel(null); setReadOpen(!readOpen); }}>
                {readOpen ? "Close the read" : "Read their hand"} <span className="tt-mk">R</span>
              </button>
            )}
            {canReport() && (
              <button type="button" role="menuitem" className="tt-mi" onClick={() => setOpenPanel("report")}>
                Report a problem <span className="tt-mk">!</span>
              </button>
            )}
            <button type="button" role="menuitem" className="tt-mi" onClick={() => setOpenPanel("settings")}>
              Settings
            </button>
            {onConcede && (
              <button type="button" role="menuitem" className="tt-mi" onClick={() => { setOpenPanel(null); onConcede(); }}>
                Concede
              </button>
            )}
          </div>
        )}
        {openPanel === "report" && (
          <div className="tt-menu" style={{ top: 60, right: 28 }} role="dialog" aria-label="Report a problem">
            <ReportForm viewer={me} onClose={() => setOpenPanel(null)} />
          </div>
        )}
        {openPanel === "settings" && <TableSettings top={60} right={28} />}
        {openPanel === "stops" && <StopsEditor opponentName={oppName} top={LOOK.has("board") ? 44 : 394} myTurn={myTurn} />}
        {openPanel === "keys" && (
          <KeysSheet
            opponentName={oppName}
            top={150}
            takeback={takeback ? takebackLabel(takeback) : null}
          />
        )}
        <LibraryPrompt />
        <SearchPrompt />
        <OpeningPrompt opponent={opponent} opponentName={oppName} hold={holdOpening} />
        <TableGameOver opponent={opponent} opponentName={oppName} />
        <TableSideboard opponent={opponent} opponentName={oppName} />
        <TableMotion />
      </div>
      {combat.picker}
    </div>
  );
}
