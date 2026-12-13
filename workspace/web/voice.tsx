import { useEffect, useRef, useState } from 'react';
import { ApiError, apiBytes } from './api.ts';
import { useApi } from './ui.tsx';
import type { VoiceNote } from './types.ts';

export interface Meta { voice?: boolean }
export const useMeta = () => useApi<Meta>('/meta').data;

const pickMime = () => ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4', 'audio/ogg'].find((t) => typeof MediaRecorder !== 'undefined' && MediaRecorder.isTypeSupported(t)) ?? '';
const clock = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;

/**
 * Record button. Click to start, click again to stop; the recording is uploaded and
 * `onNote` gets the saved note.
 */
export function Mic({ game, matchId, onNote, label, onError }: { game: number; matchId?: string; onNote: (n: VoiceNote) => void; label?: string; onError: (msg: string) => void }) {
  const [state, setState] = useState<'idle' | 'rec' | 'sending'>('idle');
  const [secs, setSecs] = useState(0);
  const rec = useRef<MediaRecorder | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const live = useRef(true);
  // Closing the form mid-recording discards the recording.
  useEffect(() => () => { live.current = false; window.clearInterval(timer.current); if (rec.current?.state === 'recording') rec.current.stop(); rec.current?.stream.getTracks().forEach((t) => t.stop()); }, []);

  const start = async () => {
    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === 'undefined') { onError("This browser can't record audio."); return; }
    let stream: MediaStream;
    try { stream = await navigator.mediaDevices.getUserMedia({ audio: true }); } catch { onError('Microphone access was blocked.'); return; }
    const mime = pickMime();
    const r = new MediaRecorder(stream, mime ? { mimeType: mime } : undefined);
    const chunks: Blob[] = [];
    r.ondataavailable = (e) => { if (e.data.size) chunks.push(e.data); };
    r.onstop = async () => {
      stream.getTracks().forEach((t) => t.stop());
      window.clearInterval(timer.current);
      const type = (r.mimeType || mime || 'audio/webm').split(';')[0];
      const blob = new Blob(chunks, { type });
      if (!live.current) return;
      if (!blob.size) { setState('idle'); return; }
      setState('sending');
      const q = new URLSearchParams({ game: String(game), ...(matchId ? { matchId } : {}) });
      try { const n = await (await apiBytes(`/voice?${q}`, { body: blob, type })).json(); if (live.current) onNote(n); }
      catch (e) { if (live.current) onError(e instanceof ApiError ? e.message : 'Upload failed.'); }
      finally { if (live.current) setState('idle'); }
    };
    rec.current = r;
    r.start(1000);
    setSecs(0);
    timer.current = window.setInterval(() => setSecs((s) => s + 1), 1000);
    setState('rec');
  };
  const stop = () => rec.current?.state === 'recording' && rec.current.stop();

  return (
    <button type="button" className={`btn small mic ${state === 'rec' ? 'rec' : ''}`} disabled={state === 'sending'} onClick={state === 'rec' ? stop : start}
      aria-label={state === 'rec' ? 'Stop recording' : `Record ${label ?? 'a voice note'}`} title={state === 'rec' ? 'Stop' : 'Record'}>
      {state === 'rec' ? <>■ {clock(secs)}</> : state === 'sending' ? '…' : label ? <>● {label}</> : '●'}
    </button>
  );
}

/** Plays a saved recording. Audio needs the team password, so it is fetched as a blob. */
export function Playback({ note }: { note: VoiceNote }) {
  const [url, setUrl] = useState<string>();
  const [err, setErr] = useState(false);
  useEffect(() => () => { if (url) URL.revokeObjectURL(url); }, [url]);
  if (url) return <audio src={url} controls autoPlay style={{ height: 32, maxWidth: 260 }} />;
  return (
    <button type="button" className="link small" onClick={async () => {
      try { setUrl(URL.createObjectURL(await (await apiBytes(`/voice/${note.id}/audio`)).blob())); } catch { setErr(true); }
    }}>{err ? 'Recording missing' : '▶ Listen'}</button>
  );
}
