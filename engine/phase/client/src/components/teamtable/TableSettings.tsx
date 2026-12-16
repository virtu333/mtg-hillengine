import type { ReactNode } from "react";

import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { useMotionLevel, useMotionPrefs } from "./motion/prefs.ts";
import { playCue } from "./motion/sounds.ts";
import type { MotionLevel } from "./motion/timing.ts";
import { useTableStore } from "./tableStore.ts";

/**
 * The table's own Settings sheet. It shows only what changes something on the
 * team table, and writes the same stored values as Phase's dialog and the
 * table's other controls, so the two never disagree.
 */
export function TableSettings({ top, right }: { top: number; right: number }) {
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  return (
    <div className="tt-menu tt-settings" style={{ top, right }} role="dialog" aria-label="Settings">
      <div className="tt-set-head">
        <h2>Settings</h2>
        <button type="button" className="tt-set-x" aria-label="Close settings" onClick={() => setOpenPanel(null)}>
          ×
        </button>
      </div>

      <Group title="Play">
        <Row label="Stops">
          <button type="button" className="tt-set-btn" onClick={() => setOpenPanel("stops")}>
            Edit
          </button>
        </Row>
        <Row label="Keys">
          <button type="button" className="tt-set-btn" onClick={() => setOpenPanel("keys")}>
            Show
          </button>
        </Row>
      </Group>

      <Group title="Look">
        <MotionRow />
        <CardArtRow />
      </Group>

      <Group title="Sound">
        <VolumeRow />
        <GameSoundsRow />
        <TurnAlertRow />
      </Group>
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="tt-set-group" aria-label={title}>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="tt-set-row">
      <span>{label}</span>
      {children}
    </div>
  );
}

interface Choice<T> {
  value: T;
  label: string;
}

/** A labelled row of pressable options; `isOn` says which are pressed. */
function Choices<T extends string | boolean>({
  label,
  choices,
  isOn,
  pick,
}: {
  label: string;
  choices: Choice<T>[];
  isOn: (value: T) => boolean;
  pick: (value: T) => void;
}) {
  return (
    <Row label={label}>
      <span className="tt-m-seg" role="group" aria-label={label}>
        {choices.map((c) => (
          <button
            key={String(c.value)}
            type="button"
            className={`tt-m-opt${isOn(c.value) ? " on" : ""}`}
            aria-pressed={isOn(c.value)}
            onClick={() => pick(c.value)}
          >
            {c.label}
          </button>
        ))}
      </span>
    </Row>
  );
}

const MOTION: Choice<MotionLevel>[] = [
  { value: "full", label: "Full" },
  { value: "reduced", label: "Reduced" },
  { value: "off", label: "Off" },
];

function MotionRow() {
  const level = useMotionLevel();
  const setLevel = useMotionPrefs((s) => s.setLevel);
  return <Choices label="Motion" choices={MOTION} isOn={(v) => v === level} pick={setLevel} />;
}

const CARD_ART: Choice<boolean>[] = [
  { value: true, label: "Owner's" },
  { value: false, label: "Mine" },
];

function CardArtRow() {
  const owner = usePreferencesStore((s) => s.showOwnerPrintings);
  const set = usePreferencesStore((s) => s.setShowOwnerPrintings);
  return <Choices label="Card art" choices={CARD_ART} isOn={(v) => v === owner} pick={set} />;
}

const ON_OFF: Choice<boolean>[] = [
  { value: true, label: "On" },
  { value: false, label: "Off" },
];

function GameSoundsRow() {
  const sounds = useMotionPrefs((s) => s.sounds);
  const setSounds = useMotionPrefs((s) => s.setSounds);
  return (
    <Choices
      label="Game sounds"
      choices={ON_OFF}
      isOn={(v) => v === sounds}
      pick={(on) => {
        setSounds(on);
        // Turning sounds on is a click, so the browser lets audio start; play one to show what they sound like.
        if (on && !sounds) playCue("place");
      }}
    />
  );
}

function VolumeRow() {
  const volume = usePreferencesStore((s) => (s.masterMuted ? 0 : s.masterVolume));
  const setVolume = usePreferencesStore((s) => s.setMasterVolume);
  const setMuted = usePreferencesStore((s) => s.setMasterMuted);
  return (
    <Row label="Volume">
      <span className="tt-set-vol">
        <input
          type="range"
          min={0}
          max={100}
          step={5}
          value={volume}
          aria-label="Volume"
          onChange={(e) => {
            const v = Number(e.target.value);
            setVolume(v);
            setMuted(v === 0);
          }}
        />
        <span aria-hidden="true">{volume}</span>
      </span>
    </Row>
  );
}

type AlertKind = "sound" | "title";

const ALERTS: Choice<AlertKind>[] = [
  { value: "sound", label: "Sound" },
  { value: "title", label: "Tab title" },
];

/** How the table tells you it is your turn to act after a wait. Either, both or neither. */
function TurnAlertRow() {
  const sound = usePreferencesStore((s) => s.priorityAlertSound);
  const title = usePreferencesStore((s) => s.priorityAlertTitle);
  const setSound = usePreferencesStore((s) => s.setPriorityAlertSound);
  const setTitle = usePreferencesStore((s) => s.setPriorityAlertTitle);
  return (
    <Choices
      label="Your turn to act"
      choices={ALERTS}
      isOn={(v) => (v === "sound" ? sound : title)}
      pick={(v) => (v === "sound" ? setSound(!sound) : setTitle(!title))}
    />
  );
}
