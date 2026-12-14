import { useMotionLevel, useMotionPrefs } from "./prefs.ts";
import { playCue } from "./sounds.ts";
import type { MotionLevel } from "./timing.ts";

const LEVELS: { level: MotionLevel; label: string }[] = [
  { level: "full", label: "Full" },
  { level: "reduced", label: "Reduced" },
  { level: "off", label: "Off" },
];

/** Two rows for the table's ⋯ menu: how much moves, and whether the table makes sounds. */
export function MotionMenuItems() {
  const level = useMotionLevel();
  const setLevel = useMotionPrefs((s) => s.setLevel);
  const sounds = useMotionPrefs((s) => s.sounds);
  const setSounds = useMotionPrefs((s) => s.setSounds);
  return (
    <>
      <div className="tt-mi tt-m-row" role="group" aria-label="Motion">
        <span>Motion</span>
        <span className="tt-m-seg">
          {LEVELS.map(({ level: l, label }) => (
            <button
              key={l}
              type="button"
              className={`tt-m-opt${level === l ? " on" : ""}`}
              aria-pressed={level === l}
              onClick={() => setLevel(l)}
            >
              {label}
            </button>
          ))}
        </span>
      </div>
      <button
        type="button"
        role="menuitemcheckbox"
        aria-checked={sounds}
        className="tt-mi"
        onClick={() => {
          setSounds(!sounds);
          // Turning sounds on is a click, so the browser lets audio start; play one to show what they sound like.
          if (!sounds) playCue("place");
        }}
      >
        <span>Sounds</span>
        <span className="tt-mk">{sounds ? "On" : "Off"}</span>
      </button>
    </>
  );
}
