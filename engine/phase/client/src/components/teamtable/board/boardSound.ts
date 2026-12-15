import { useEffect } from "react";

import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import type { BoardId } from "./boards.ts";
import { useBoardPrefs } from "./boardPrefs.ts";

/**
 * A quiet room sound for each board, made on the fly: a low hum for Grid, a
 * soft open fifth for Temple, wind and the odd bird for Forest, a slow pad
 * for Night sky. Felt has none. Off unless the player turns it on; follows
 * Phase's master volume and mute, and stops while the tab is hidden.
 */

/** How loud the room is next to the game's own sounds, before master volume. */
const ROOM_LEVEL = 0.6;

interface Room {
  ctx: AudioContext;
  out: GainNode;
  timers: number[];
  sources: AudioScheduledSourceNode[];
}

/** Rooms already taken down; a chirp timed just before that stays silent. */
const closed = new WeakSet<GainNode>();

/** One context for every room, like the game's own sounds: switching boards rebuilds the nodes, not the context. */
let shared: AudioContext | null = null;
function context(): AudioContext | null {
  if (typeof window === "undefined" || typeof window.AudioContext !== "function") return null;
  if (!shared || shared.state === "closed") shared = new AudioContext();
  return shared;
}

function masterGain(): number {
  const prefs = usePreferencesStore.getState();
  if (prefs.masterMuted) return 0;
  return Math.max(0, Math.min(1, prefs.masterVolume / 100)) * ROOM_LEVEL;
}

/** Seeded, so every client builds the same sound. */
function noiseBuffer(ctx: AudioContext, seconds: number, brown: boolean): AudioBuffer {
  const buf = ctx.createBuffer(1, Math.floor(ctx.sampleRate * seconds), ctx.sampleRate);
  const data = buf.getChannelData(0);
  let seed = 4242;
  let last = 0;
  for (let i = 0; i < data.length; i++) {
    // Math.imul keeps all 32 bits; a plain multiply loses the low bits past 2^53 and the noise repeats every quarter second.
    seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
    const white = (seed / 0x7fffffff) * 2 - 1;
    if (brown) {
      last = (last + 0.02 * white) / 1.02;
      data[i] = last * 3.5;
    } else {
      data[i] = white;
    }
  }
  return buf;
}

function build(board: BoardId): Room | null {
  if (board === "felt") return null;
  const ctx = context();
  if (!ctx) return null;
  const out = ctx.createGain();
  out.gain.value = masterGain();
  out.connect(ctx.destination);
  const timers: number[] = [];
  const sources: AudioScheduledSourceNode[] = [];

  const bed = (type: BiquadFilterType, freq: number, gain: number, brown: boolean, q = 1) => {
    const src = ctx.createBufferSource();
    src.buffer = noiseBuffer(ctx, 3, brown);
    src.loop = true;
    const filter = ctx.createBiquadFilter();
    filter.type = type;
    filter.frequency.value = freq;
    filter.Q.value = q;
    const g = ctx.createGain();
    g.gain.value = gain;
    src.connect(filter).connect(g).connect(out);
    src.start();
    sources.push(src);
    return g;
  };
  const tone = (freq: number, gain: number, type: OscillatorType = "sine") => {
    const osc = ctx.createOscillator();
    osc.type = type;
    osc.frequency.value = freq;
    const g = ctx.createGain();
    g.gain.value = gain;
    osc.connect(g).connect(out);
    osc.start();
    sources.push(osc);
    return { osc, g };
  };
  const wobble = (param: AudioParam, rate: number, depth: number) => {
    const lfo = ctx.createOscillator();
    lfo.frequency.value = rate;
    const g = ctx.createGain();
    g.gain.value = depth;
    lfo.connect(g).connect(param);
    lfo.start();
    sources.push(lfo);
  };
  const chirp = (from: number, to: number, dur: number, gain: number) => {
    // A paused context keeps its clock still: chirps queued meanwhile would all play at once on resume.
    if (ctx.state !== "running" || closed.has(out)) return;
    const t = ctx.currentTime + 0.01;
    const osc = ctx.createOscillator();
    osc.frequency.setValueAtTime(from, t);
    osc.frequency.exponentialRampToValueAtTime(to, t + dur);
    const g = ctx.createGain();
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(gain, t + 0.005);
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
    osc.connect(g).connect(out);
    osc.start(t);
    osc.stop(t + dur + 0.02);
  };
  let tick = 0;
  // Fixed patterns (no Math.random), so a room sounds the same each time.
  const every = (ms: number, fn: (n: number) => void) => timers.push(window.setInterval(() => fn(tick++), ms));

  if (board === "grid") {
    const hum = tone(55, 0.03, "sawtooth");
    const low = ctx.createBiquadFilter();
    low.type = "lowpass";
    low.frequency.value = 320;
    hum.osc.disconnect();
    hum.osc.connect(low).connect(hum.g);
    wobble(low.frequency, 0.08, 180);
    tone(110, 0.012);
  } else if (board === "temple") {
    const a = tone(220, 0.012);
    const b = tone(330, 0.008);
    wobble(a.g.gain, 0.09, 0.006);
    wobble(b.g.gain, 0.13, 0.005);
    bed("bandpass", 1400, 0.02, false, 0.7);
  } else if (board === "forest") {
    const wind = bed("lowpass", 700, 0.08, true);
    wobble(wind.gain, 0.07, 0.05);
    every(2300, (n) => {
      if (n % 3 === 2) return;
      chirp(3200 + (n % 4) * 220, 4300, 0.09, 0.02);
      window.setTimeout(() => chirp(3600 + (n % 3) * 180, 4000, 0.07, 0.015), 140);
    });
  } else if (board === "night") {
    [196, 293.66, 392].forEach((f, i) => {
      const voice = tone(f, 0.007);
      wobble(voice.g.gain, 0.05 + i * 0.03, 0.005);
    });
    every(1800, (n) => {
      if (n % 5 === 1 || n % 5 === 3) chirp(2349 + (n % 7) * 60, 2300, 0.6, 0.006);
    });
  }
  return { ctx, out, timers, sources };
}

function close(room: Room | null): void {
  if (!room) return;
  room.timers.forEach((t) => window.clearInterval(t));
  closed.add(room.out);
  for (const src of room.sources) {
    try {
      src.stop();
    } catch {
      // Already stopped.
    }
  }
  room.out.disconnect();
}

/** Plays the board's room sound while the player has it on. Mount once, with the table. */
export function useBoardSound(board: BoardId): void {
  const on = useBoardPrefs((s) => s.sound);
  useEffect(() => {
    if (!on || board === "felt") return;
    let room: Room | null = build(board);
    if (!room) return;
    const sync = () => {
      if (!room) return;
      if (document.hidden) void room.ctx.suspend().catch(() => {});
      else void room.ctx.resume().catch(() => {});
    };
    // A sound turned on in an earlier visit starts suspended until the player clicks.
    const wake = () => sync();
    const unsubscribe = usePreferencesStore.subscribe(() => {
      if (room) room.out.gain.value = masterGain();
    });
    document.addEventListener("visibilitychange", sync);
    window.addEventListener("pointerdown", wake, true);
    sync();
    return () => {
      document.removeEventListener("visibilitychange", sync);
      window.removeEventListener("pointerdown", wake, true);
      unsubscribe();
      close(room);
      room = null;
    };
  }, [board, on]);
}
