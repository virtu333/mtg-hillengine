import { useEffect } from "react";

import type { GameEvent } from "../../../adapter/types.ts";
import { setTableOwnsPresentation } from "../../../animation/director.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { useMotionPrefs } from "./prefs.ts";

/**
 * The team table's sounds: off unless a player turns them on in the table's
 * menu. Short, quiet, table-like sounds made on the fly (a card put down, a
 * card sent to the stack, a hit, a card going to the graveyard), at most one
 * per engine update, and only for public events, so both players hear the
 * same thing for the same play and nothing sounds for a choice only one of
 * them can see.
 */

export type Cue = "hit" | "gone" | "cast" | "place";

/** Most important first: one update plays only its first matching cue. */
const CUE_ORDER: { cue: Cue; matches: (event: GameEvent) => boolean }[] = [
  {
    cue: "hit",
    matches: (e) => (e.type === "LifeChanged" && e.data.amount < 0) || (e.type === "DamageDealt" && e.data.amount > 0),
  },
  {
    cue: "gone",
    matches: (e) => e.type === "CreatureDestroyed" || e.type === "PermanentSacrificed" || e.type === "SpellCountered",
  },
  { cue: "cast", matches: (e) => e.type === "SpellCast" },
  { cue: "place", matches: (e) => e.type === "LandPlayed" || e.type === "TokenCreated" },
];

export function pickCue(events: readonly GameEvent[]): Cue | null {
  for (const { cue, matches } of CUE_ORDER) if (events.some(matches)) return cue;
  return null;
}

let ctx: AudioContext | null = null;
let noise: AudioBuffer | null = null;

function audio(): AudioContext | null {
  if (typeof window === "undefined" || typeof window.AudioContext !== "function") return null;
  if (!ctx) {
    ctx = new AudioContext();
    const length = Math.floor(ctx.sampleRate * 0.25);
    noise = ctx.createBuffer(1, length, ctx.sampleRate);
    const data = noise.getChannelData(0);
    let seed = 12345;
    for (let i = 0; i < length; i++) {
      // Deterministic white noise, so every client's sound is the same.
      seed = (seed * 1103515245 + 12345) & 0x7fffffff;
      data[i] = (seed / 0x7fffffff) * 2 - 1;
    }
  }
  return ctx;
}

/** Master volume from Phase's settings, so the table follows the same mute. */
function masterGain(): number {
  const prefs = usePreferencesStore.getState();
  if (prefs.masterMuted) return 0;
  return Math.max(0, Math.min(1, prefs.masterVolume / 100));
}

interface Voice {
  /** Band-pass centre (Hz) at the start and end. */
  from: number;
  to: number;
  q: number;
  /** Seconds. */
  decay: number;
  peak: number;
  /** A low sine under the noise, for weight (Hz), or none. */
  body?: number;
}

const VOICES: Record<Cue, Voice> = {
  // A card put down on felt.
  place: { from: 900, to: 650, q: 0.9, decay: 0.07, peak: 0.32, body: 120 },
  // A card flicked forward onto the stack.
  cast: { from: 2600, to: 1800, q: 1.2, decay: 0.045, peak: 0.22 },
  // A dull knock.
  hit: { from: 500, to: 300, q: 0.8, decay: 0.09, peak: 0.3, body: 85 },
  // A card swept off the table.
  gone: { from: 1600, to: 500, q: 0.7, decay: 0.13, peak: 0.2 },
};

export function playCue(cue: Cue): void {
  const gain = masterGain();
  const ac = gain > 0 ? audio() : null;
  if (!ac || !noise) return;
  const play = () => {
    const v = VOICES[cue];
    const t = ac.currentTime + 0.005;
    const out = ac.createGain();
    out.gain.value = gain;
    out.connect(ac.destination);

    const src = ac.createBufferSource();
    src.buffer = noise;
    const band = ac.createBiquadFilter();
    band.type = "bandpass";
    band.Q.value = v.q;
    band.frequency.setValueAtTime(v.from, t);
    band.frequency.exponentialRampToValueAtTime(v.to, t + v.decay);
    const env = ac.createGain();
    env.gain.setValueAtTime(0, t);
    env.gain.linearRampToValueAtTime(v.peak, t + 0.003);
    env.gain.exponentialRampToValueAtTime(0.0001, t + v.decay);
    src.connect(band).connect(env).connect(out);
    src.start(t);
    src.stop(t + v.decay + 0.02);

    if (v.body) {
      const osc = ac.createOscillator();
      osc.type = "sine";
      osc.frequency.setValueAtTime(v.body, t);
      osc.frequency.exponentialRampToValueAtTime(v.body * 0.7, t + v.decay);
      const bodyEnv = ac.createGain();
      bodyEnv.gain.setValueAtTime(0, t);
      bodyEnv.gain.linearRampToValueAtTime(v.peak * 0.6, t + 0.004);
      bodyEnv.gain.exponentialRampToValueAtTime(0.0001, t + v.decay * 1.2);
      osc.connect(bodyEnv).connect(out);
      osc.start(t);
      osc.stop(t + v.decay * 1.2 + 0.02);
    }
    src.onended = () => out.disconnect();
  };
  if (ac.state === "running") {
    play();
    return;
  }
  // A context made before the player clicked anything starts suspended. Resume
  // it, but drop this cue if that takes long: a late sound is worse than none.
  const asked = performance.now();
  void ac.resume().then(() => {
    if (performance.now() - asked < 150) play();
  }).catch(() => {});
}

/**
 * Mount with the table: Phase's own presentation (animation queue and its
 * sound effects) stands down while the table is up, and the table's sounds
 * play for each update if the player turned them on.
 */
export function useTableSounds(): void {
  useEffect(() => {
    setTableOwnsPresentation(true);
    const unsubscribe = useGameStore.subscribe((state, prev) => {
      if (state.gameState === prev.gameState || state.events === prev.events) return;
      if (!useMotionPrefs.getState().sounds) return;
      if (typeof document !== "undefined" && document.hidden) return;
      const cue = pickCue(state.events);
      if (cue) playCue(cue);
    });
    return () => {
      unsubscribe();
      setTableOwnsPresentation(false);
    };
  }, []);
}
