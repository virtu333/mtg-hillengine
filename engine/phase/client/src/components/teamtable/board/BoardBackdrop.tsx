import "./board.css";

import type { CSSProperties } from "react";

import { useMotionLevel } from "../motion/prefs.ts";
import type { BoardId } from "./boards.ts";
import { useBoardSound } from "./boardSound.ts";

/** Where the step strip sits on the drawn table: the line between the two battlefields. */
const MID_Y = 368;

/** Dots for a sky or for drifting dust: one box-shadow list, the same on every client. */
function dots(count: number, seed: number, color: string, w = 2560, h = 1600): string {
  let s = seed;
  const next = () => {
    s = (s * 1103515245 + 12345) & 0x7fffffff;
    return s / 0x7fffffff;
  };
  const out: string[] = [];
  for (let i = 0; i < count; i++) {
    const x = Math.round(next() * w);
    const y = Math.round(next() * h);
    const big = next() < 0.2 ? 1 : 0;
    out.push(`${x}px ${y}px 0 ${big}px ${color}`);
  }
  return out.join(",");
}

const STARS_A = dots(110, 7, "rgba(255, 255, 255, 0.75)");
const STARS_B = dots(80, 31, "rgba(200, 215, 255, 0.5)");
const MOTES = dots(60, 53, "rgba(255, 236, 200, 0.35)");

function Fern({ corner }: { corner: "top-left" | "bottom-right" }) {
  return (
    <svg className={`tb-f-fern tb-f-${corner} tb-amb`} width="320" height="320" viewBox="0 0 300 300" aria-hidden="true">
      <g fill="#071009" opacity="0.85" transform={corner === "bottom-right" ? "rotate(180 150 150)" : undefined}>
        <path d="M0 0 C120 30 210 120 260 260 C200 150 110 80 0 60Z" />
        <path d="M0 70 C80 90 150 150 190 250 C140 170 80 130 0 120Z" />
        <path d="M40 0 C120 0 220 40 300 120 C210 70 120 40 40 30Z" />
      </g>
    </svg>
  );
}

function Decoration({ board }: { board: BoardId }) {
  switch (board) {
    case "grid":
      return (
        <>
          <div className="tb-g-floor"><div className="tb-g-plane tb-amb" /></div>
          <div className="tb-g-ceil"><div className="tb-g-plane tb-amb" /></div>
          <div className="tb-g-hz" />
        </>
      );
    case "temple":
      return (
        <>
          <div className="tb-t-pillar" style={{ left: 0 }} />
          <div className="tb-t-pillar" style={{ right: 0 }} />
          <div className="tb-t-ring" />
          <div className="tb-t-ring tb-t-inner" />
          <div className="tb-t-shaft tb-amb" style={{ left: "26%" }} />
          <div className="tb-t-shaft tb-amb" style={{ left: "49%", width: 90, animationDuration: "13s" }} />
          <div className="tb-t-shaft tb-amb" style={{ left: "71%", width: 110, animationDuration: "9s" }} />
          <div className="tb-dots tb-rise tb-amb" style={{ boxShadow: MOTES }} />
        </>
      );
    case "night":
      return (
        <>
          <div className="tb-n-aurora tb-amb" />
          <div className="tb-dots tb-twinkle tb-amb" style={{ boxShadow: STARS_A }} />
          <div className="tb-dots tb-twinkle tb-amb" style={{ boxShadow: STARS_B, animationDuration: "8s", animationDirection: "alternate-reverse" }} />
          <div className="tb-n-low" />
        </>
      );
    case "forest":
      return (
        <>
          <div className="tb-f-light tb-amb" />
          <Fern corner="top-left" />
          <Fern corner="bottom-right" />
        </>
      );
    default:
      return null;
  }
}

/**
 * The room behind the table. Mount it as the table root's first child: it
 * fills the root, takes no clicks, and moves only at Motion: Full.
 */
export function BoardBackdrop({ board, scale, stageLeft, stageWidth }: { board: BoardId; scale: number; stageLeft: number; stageWidth: number }) {
  const level = useMotionLevel();
  useBoardSound(board);
  if (board === "felt") return null;
  const style = {
    "--tb-mid-y": `${Math.round(MID_Y * scale)}px`,
    "--tb-mid-x": `${Math.round(stageLeft + stageWidth / 2)}px`,
    "--tb-s": String(scale),
  } as CSSProperties;
  return (
    <div className="tt-board" data-board={board} data-still={level === "full" ? undefined : ""} style={style} aria-hidden="true">
      <Decoration board={board} />
    </div>
  );
}
