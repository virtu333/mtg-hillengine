import { useEffect, useRef, type ReactNode } from "react";

import { audioManager } from "../../audio/AudioManager.ts";
import { usePreferencesStore } from "../../stores/preferencesStore.ts";
import { BoardRow, BoardSoundRow } from "./board/BoardRows.tsx";
import { useMotionLevel, useMotionPrefs } from "./motion/prefs.ts";
import { playCue } from "./motion/sounds.ts";
import type { MotionLevel } from "./motion/timing.ts";
import { cancelPassPress } from "./passPress.ts";
import { PayManaRow } from "./PayManaRow.tsx";
import { useTableStore } from "./tableStore.ts";

/**
 * The table's own Settings sheet. It shows only what changes something on the
 * team table, and writes the same stored values as Phase's dialog and the
 * table's other controls, so the two never disagree.
 */
export function TableSettings({ top, right }: { top: number; right: number }) {
  const setOpenPanel = useTableStore((s) => s.setOpenPanel);
  const close = useRef<HTMLButtonElement>(null);
  // Opening it drops a Space press still going down, and puts focus inside.
  useEffect(() => {
    cancelPassPress();
    close.current?.focus();
  }, []);
  return (
    <div className="tt-menu tt-settings" style={{ top, right }} role="dialog" aria-label="Settings">
      <div className="tt-set-head">
        <h2>Settings</h2>
        <button ref={close} type="button" className="tt-set-x" aria-label="Close settings" onClick={() => setOpenPanel(null)}>
          ×
        </button>
      </div>

      <Group title="Play">
        <PayManaRow />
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
        <BoardRow />
        <MotionRow />
        <CardArtRow />
      </Group>

      <Group title="Sound">
        <VolumeRow />
        <GameSoundsRow />
        <BoardSoundRow />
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

/** Phase's master volume. Mute stays the speaker button's: a muted player sees 0, and moving the slider up unmutes, as that button's own slider does. */
function VolumeRow() {
  const volume = usePreferencesStore((s) => (s.masterMuted ? 0 : s.masterVolume));
  const muted = usePreferencesStore((s) => s.masterMuted);
  const setVolume = usePreferencesStore((s) => s.setMasterVolume);
  const setMuted = usePreferencesStore((s) => s.setMasterMuted);
  return (
    <Row label="Volume">
      <span className="tt-set-vol">
        <input
          type="range"
          min={0}
          max={100}
          value={volume}
          aria-label="Volume"
          onChange={(e) => {
            const v = Number(e.target.value);
            setVolume(v);
            if (muted && v > 0) {
              setMuted(false);
              // Muting tore Phase's audio down; this brings it back for the turn chime.
              audioManager.ensurePlayback();
            }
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

/**
 * How the table tells you it is your turn to act after a wait. Either, both or
 * neither. The chime is a Phase sound effect, so Sound shows on only when sound
 * effects can play, and turning it on lets them.
 */
function TurnAlertRow() {
  const sound = usePreferencesStore((s) => s.priorityAlertSound && !s.sfxMuted && s.sfxVolume > 0);
  const title = usePreferencesStore((s) => s.priorityAlertTitle);
  const setTitle = usePreferencesStore((s) => s.setPriorityAlertTitle);
  const pickSound = () => {
    const prefs = usePreferencesStore.getState();
    if (sound) {
      prefs.setPriorityAlertSound(false);
      return;
    }
    prefs.setPriorityAlertSound(true);
    if (prefs.sfxMuted) prefs.setSfxMuted(false);
    if (prefs.sfxVolume <= 0) prefs.setSfxVolume(SFX_VOLUME_FOR_ALERT);
    audioManager.ensurePlayback();
  };
  return (
    <Choices
      label="Your turn to act"
      choices={ALERTS}
      isOn={(v) => (v === "sound" ? sound : title)}
      pick={(v) => (v === "sound" ? pickSound() : setTitle(!title))}
    />
  );
}

/** Phase's own default sound-effect volume, for a player who had turned effects all the way down. */
const SFX_VOLUME_FOR_ALERT = 70;
