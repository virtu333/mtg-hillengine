import { useEffect, useRef, useState } from "react";

/**
 * This player's mulligan note for one game, and the Later and Dismiss marks, saved to the
 * workspace (PUT /api/auth/opening-hands, which keeps a field a save leaves out).
 *
 * The saves follow the game notes' rules: one save per game at a time, carrying only the fields
 * still unsent, so an older save can't land after a newer one; "Saved" only once nothing is
 * unsent; a failed save goes again on a timer. The note takes no typing until the saved copy
 * is read, so a note can't replace one the player hasn't seen.
 *
 * Each note save names the saved note it was written from (`noteBase`). If the note was changed
 * somewhere else meanwhile (another tab, the Hands tab), the workspace saves nothing and answers
 * 409 with what it holds: both texts are kept in the box and saved together.
 */
export interface TableHandRow {
  game: number;
  mulligans: number;
  seen: string[][];
  bottom: string[];
  note: string;
  later: boolean;
  dismissed: boolean;
  filed: boolean;
}

/** failed: tried again on a timer; refused: the workspace said no and won't change its mind; signin: signed out. */
/** merged: saved, after the note was found changed somewhere else too and both texts were kept. */
export type NoteStatus = "" | "saving" | "saved" | "merged" | "failed" | "refused" | "signin";
export type ReadState = "loading" | "failed" | "signin" | "ok";

const SAVE_DELAY_MS = 800;
const RETRY_MS = [3000, 10000, 30000];
const READ_TIMEOUT_MS = 8000;
const SAVE_TIMEOUT_MS = 10000;
/** Conflicts in a row before a note is given up as refused (another tab saving all the time). */
const MAX_CONFLICTS = 3;

type Field = "note" | "later" | "dismissed";
const FIELDS: Field[] = ["note", "later", "dismissed"];

interface Written {
  value: string | boolean;
  version: number;
  /** The newest version a save that counts confirmed. */
  saved: number;
  /** When (on this page's clock) that save was confirmed. */
  savedAt: number;
}

interface Outbox {
  key: string;
  game: number;
  fields: Partial<Record<Field, Written>>;
  /** Saves out for this game, a copy sent on page hide included: the next save waits until none is. */
  inFlight: number;
  /** The failure of the last save that counted, held until nothing is in flight. */
  failure: number | null;
  failures: number;
  timer?: ReturnType<typeof setTimeout>;
  status: NoteStatus;
  /** The saved note the unsent note was written from: undefined until the box first takes typing. */
  noteBase?: string;
  /** Notes in saves still out: a copy sent beside one of them may land after it. */
  pendingNotes: string[];
  /** Conflicts in a row, and whether the note now unsent holds both texts of one. */
  conflicts: number;
  merged: boolean;
}

interface Listener {
  status: (s: NoteStatus) => void;
  /** The row a save answered with, and when (on this page's clock) it was confirmed. */
  row: (r: TableHandRow, at: number) => void;
  /** The note's text changed under the box: both texts of a conflict. */
  note: (text: string) => void;
}

/** Orders this page's saves and reads: a read asked after a save was confirmed already has it. */
let clock = 0;
const outboxes = new Map<string, Outbox>();
const listeners = new Map<string, Set<Listener>>();
/** Games ("key#game") whose note box the player opened: it stays open on every mulligan screen after. */
const opened = new Set<string>();
const openedListeners = new Set<() => void>();

export function openNote(id: string) {
  opened.add(id);
  for (const l of openedListeners) l();
}

/** Whether the player opened this game's note box (`id` is "key#game"). */
export function useNoteOpened(id: string): boolean {
  const [, bump] = useState(0);
  useEffect(() => {
    const l = () => bump((n) => n + 1);
    openedListeners.add(l);
    return () => void openedListeners.delete(l);
  }, []);
  return opened.has(id);
}
/**
 * The newest row this page has seen for each game (from a read or a save's answer), and when.
 * The note box opens on each mulligan screen in turn: a box for a game this page already read
 * takes typing at once instead of waiting on a new read.
 */
const known = new Map<string, { row: TableHandRow | null; at: number }>();
function learn(id: string, row: TableHandRow | null, at: number) {
  const k = known.get(id);
  if (!k || k.at <= at) known.set(id, { row, at });
}
const idOf = (key: string, game: number) => `${key}#${game}`;

function outboxFor(key: string, game: number): Outbox {
  const id = idOf(key, game);
  let o = outboxes.get(id);
  if (!o) {
    o = { key, game, fields: {}, inFlight: 0, failure: null, failures: 0, status: "", pendingNotes: [], conflicts: 0, merged: false };
    outboxes.set(id, o);
  }
  return o;
}

/** For tests: forget this page's saves. */
export function forgetMulliganNotes() {
  for (const o of outboxes.values()) clearTimeout(o.timer);
  outboxes.clear();
  listeners.clear();
  known.clear();
  opened.clear();
  clock = 0;
}

function unsent(o: Outbox): boolean {
  return FIELDS.some((f) => {
    const w = o.fields[f];
    return !!w && w.version > w.saved;
  });
}

function report(o: Outbox, status: NoteStatus) {
  o.status = status;
  for (const l of listeners.get(idOf(o.key, o.game)) ?? []) l.status(status);
}

function change(o: Outbox, field: Field, value: string | boolean, delay: number) {
  const w = o.fields[field];
  o.fields[field] = { value, version: (w?.version ?? 0) + 1, saved: w?.saved ?? 0, savedAt: w?.savedAt ?? 0 };
  listenForHide();
  report(o, "saving");
  clearTimeout(o.timer);
  o.timer = setTimeout(() => flush(o, false), delay);
}

function unsentSave(o: Outbox): { body: Record<string, unknown>; versions: Partial<Record<Field, number>> } | null {
  const versions: Partial<Record<Field, number>> = {};
  const body: Record<string, unknown> = { key: o.key, game: o.game };
  for (const f of FIELDS) {
    const w = o.fields[f];
    if (w && w.version > w.saved) {
      versions[f] = w.version;
      body[f] = w.value;
    }
  }
  // A save still out may land first; then the note it carries is the one this was written from.
  if (body.note !== undefined) body.noteBase = [o.noteBase ?? "", ...o.pendingNotes];
  return Object.keys(versions).length ? { body, versions } : null;
}

/**
 * Both texts of a note changed in two places since `base`: what each added after the base, or
 * the saved note and then this page's one.
 */
function bothNotes(base: string, saved: string, mine: string): string {
  if (saved === base || saved.trim() === mine.trim() || mine.includes(saved)) return mine;
  if (mine === base || saved.includes(mine)) return saved;
  if (base && saved.startsWith(base) && mine.startsWith(base)) return saved + mine.slice(base.length);
  return `${saved}\n\n${mine}`;
}

/** Save what is unsent now, unless a save is in flight: its answer sends the rest. */
function flush(o: Outbox, keepalive: boolean) {
  clearTimeout(o.timer);
  o.timer = undefined;
  if (o.inFlight > 0) return;
  const save = unsentSave(o);
  if (save) send(o, save, keepalive, true);
}

/** The save's failure status (0: no answer), or null and the row it answered with. */
function put(body: Record<string, unknown>, keepalive: boolean): Promise<{ failure: number | null; row: TableHandRow | null }> {
  const abort = new AbortController();
  const request = fetch("/api/auth/opening-hands", {
    method: "PUT",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    keepalive,
    signal: abort.signal,
  }).then(async (r) => {
    if (r.status === 409) {
      // The note was changed somewhere else: the answer holds what the workspace has.
      const answer = (await r.json().catch(() => null)) as { hand?: TableHandRow | null } | null;
      return { failure: 409, row: answer?.hand ?? null };
    }
    if (!r.ok) return { failure: r.status, row: null };
    const row = (await r.json().catch(() => null)) as TableHandRow | null;
    return { failure: null, row };
  });
  // A save that never answers must not hold up the saves after it: it counts as failed.
  return within(request, SAVE_TIMEOUT_MS, abort).catch(() => ({ failure: 0, row: null }));
}

/** `request`, or a rejection after `ms` (aborting it). */
function within<T>(request: Promise<T>, ms: number, abort: AbortController): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      abort.abort();
      reject(new Error("timed out"));
    }, ms);
  });
  return Promise.race([request, timeout]).finally(() => clearTimeout(timer));
}

/** A refusal other than a sign-out, a timeout or a busy server: trying again won't change it. */
const refuses = (status: number) => status >= 400 && status < 500 && status !== 401 && status !== 408 && status !== 429;

/**
 * Send `save`. Only a save that `counts` confirms the versions it carries: nothing else was in
 * flight when it left, so no older save can land after it.
 */
function send(o: Outbox, save: { body: Record<string, unknown>; versions: Partial<Record<Field, number>> }, keepalive: boolean, counts: boolean) {
  o.inFlight += 1;
  const sentNote = typeof save.body.note === "string" ? save.body.note : undefined;
  if (sentNote !== undefined) o.pendingNotes.push(sentNote);
  void put(save.body, keepalive).then(({ failure, row }) => {
    o.inFlight -= 1;
    if (sentNote !== undefined) o.pendingNotes.splice(o.pendingNotes.indexOf(sentNote), 1);
    if (counts && failure === 409 && o.conflicts < MAX_CONFLICTS && o.fields.note) {
      // Changed somewhere else since this page read it: keep both texts, and save them over
      // the note the workspace holds now.
      o.conflicts += 1;
      const w = o.fields.note;
      const saved = row?.note ?? "";
      const both = bothNotes(o.noteBase ?? "", saved, w.value as string);
      o.noteBase = saved;
      o.fields.note = { ...w, value: both, version: w.version + 1 };
      // Only when the box now shows more than this page wrote.
      if (both !== w.value) o.merged = true;
      const at = ++clock;
      const id = idOf(o.key, o.game);
      if (row && typeof row === "object") learn(id, row, at);
      for (const l of listeners.get(id) ?? []) {
        if (row && typeof row === "object") l.row(row, at);
        l.note(both);
      }
      o.failure = null;
    } else if (counts && failure === null) {
      o.failures = 0;
      o.failure = null;
      o.conflicts = 0;
      const at = ++clock;
      // The workspace now holds this save's note: later typing is written from it.
      if (sentNote !== undefined && row && typeof row === "object" && typeof row.note === "string") o.noteBase = row.note;
      for (const f of FIELDS) {
        const w = o.fields[f];
        const v = save.versions[f];
        if (w && v !== undefined && v > w.saved) {
          w.saved = v;
          w.savedAt = at;
        }
      }
      if (row && typeof row === "object") {
        learn(idOf(o.key, o.game), row, at);
        for (const l of listeners.get(idOf(o.key, o.game)) ?? []) l.row(row, at);
      }
    } else if (counts && failure !== null) {
      if (refuses(failure)) {
        // Trying again won't help, and the refused text mustn't hold up later saves.
        for (const f of FIELDS) {
          const w = o.fields[f];
          const v = save.versions[f];
          if (w && v !== undefined && v > w.saved) w.saved = v;
        }
      }
      o.failure = failure;
    }
    if (o.inFlight > 0) return;
    const failed = o.failure;
    o.failure = null;
    if (failed !== null && refuses(failed)) {
      report(o, "refused");
      if (unsent(o)) flush(o, false);
    } else if (failed !== null) {
      retryLater(o, failed);
    } else if (unsent(o)) {
      flush(o, false); // written while this save was out, or both texts of a conflict
    } else {
      report(o, o.merged ? "merged" : "saved");
      o.merged = false;
    }
  });
}

function retryLater(o: Outbox, status: number) {
  report(o, status === 401 ? "signin" : "failed");
  const wait = RETRY_MS[Math.min(o.failures, RETRY_MS.length - 1)];
  o.failures += 1;
  clearTimeout(o.timer);
  o.timer = setTimeout(() => flush(o, false), wait);
}

/** The page is hidden or closing (a phone may not say which): send what is unsent now. */
function sendBeforeHide(o: Outbox) {
  if (o.inFlight === 0) {
    flush(o, true);
    return;
  }
  // A save is in flight. Send the latest now too (the page may not come back), but that copy
  // counts for nothing: it could land before the older save, so the latest goes again once
  // both are answered.
  clearTimeout(o.timer);
  o.timer = undefined;
  const save = unsentSave(o);
  if (save) send(o, save, true, false);
}

let listening = false;
function listenForHide() {
  if (listening) return;
  listening = true;
  const onHide = (e: Event) => {
    if (e.type === "visibilitychange" && document.visibilityState !== "hidden") return;
    for (const o of outboxes.values()) sendBeforeHide(o);
  };
  window.addEventListener("pagehide", onHide);
  document.addEventListener("visibilitychange", onHide);
}

class SignedOut extends Error {}

/** What a newly opened box shows: a past failure with nothing left to send is old news. */
function openingStatus(o: Outbox | undefined): NoteStatus {
  if (!o) return "";
  return unsent(o) || o.inFlight > 0 || o.status === "saved" ? o.status : "";
}

/**
 * This player's mulligan note for one game. `row` is what the workspace holds for the game,
 * including the hand once it was sent; `readOk` is false until it was read, and the note takes
 * no typing until then.
 */
export function useMulliganNote(key: string, game: number) {
  const id = idOf(key, game);
  const [row, setRow] = useState<TableHandRow | null>(() => known.get(id)?.row ?? null);
  /** When (on this page's clock) the row shown was known; a read asked earlier can't replace it. */
  const rowAt = useRef(known.get(id)?.at ?? 0);
  const [readState, setReadState] = useState<ReadState>(() => (known.has(id) ? "ok" : "loading"));
  const read = useRef(known.has(id));
  const [note, setNote] = useState(() => {
    const v = outboxes.get(id)?.fields.note?.value;
    return typeof v === "string" ? v : (known.get(id)?.row?.note ?? "");
  });
  const [status, setStatus] = useState<NoteStatus>(() => openingStatus(outboxes.get(id)));

  // Read what the workspace holds for this game, trying again while it fails.
  useEffect(() => {
    let live = true;
    let attempt = 0;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let abort: AbortController | undefined;
    // A game this page already read stays open to typing while it is read again.
    if (!known.has(id)) {
      read.current = false;
      setReadState("loading");
    }
    const load = () => {
      abort = new AbortController();
      const askedAt = ++clock;
      const timeout = setTimeout(() => abort?.abort(), READ_TIMEOUT_MS);
      fetch(`/api/auth/opening-hands?key=${encodeURIComponent(key)}`, {
        credentials: "same-origin",
        headers: { accept: "application/json" },
        signal: abort.signal,
      })
        .then((r) => {
          if (r.status === 401) throw new SignedOut();
          if (!r.ok) throw new Error(`opening hands read ${r.status}`);
          return r.json() as Promise<unknown>;
        })
        .then((rows) => {
          if (!Array.isArray(rows)) throw new Error("opening hands read: not a list");
          if (!live) return;
          const saved = (rows as TableHandRow[]).find((r) => r.game === game) ?? null;
          learn(id, saved, askedAt);
          // A save answered after this read was asked holds a newer row (Later, Dismiss).
          if (rowAt.current <= askedAt) {
            rowAt.current = askedAt;
            setRow(saved);
          }
          // This page's note while it is unsent or was confirmed after this read was asked
          // (the read can be older); else the saved one.
          const o = outboxes.get(id);
          const w = o?.fields.note;
          const mine = w && (w.version > w.saved || w.savedAt > askedAt) ? (w.value as string) : null;
          // Shown as saved, with nothing of this page's out: typing from here is written from it.
          if (mine === null && saved && o && o.inFlight === 0) o.noteBase = saved.note;
          setNote(mine ?? saved?.note ?? (typeof w?.value === "string" ? w.value : ""));
          read.current = true;
          setReadState("ok");
        })
        .catch((err: unknown) => {
          if (!live) return;
          if (!read.current) setReadState(err instanceof SignedOut ? "signin" : "failed");
          retry = setTimeout(load, RETRY_MS[Math.min(attempt, RETRY_MS.length - 1)]);
          attempt += 1;
        })
        .finally(() => clearTimeout(timeout));
    };
    load();
    return () => {
      live = false;
      clearTimeout(retry);
      abort?.abort();
    };
  }, [key, game, id]);

  useEffect(() => {
    const l: Listener = {
      status: setStatus,
      row: (r, at) => {
        rowAt.current = at;
        setRow(r);
      },
      note: setNote,
    };
    let set = listeners.get(id);
    if (!set) listeners.set(id, (set = new Set()));
    set.add(l);
    // A save answered before this box listened reported to no box.
    setStatus(openingStatus(outboxes.get(id)));
    const o = outboxes.get(id);
    if (o && unsent(o)) flush(o, false);
    return () => {
      listeners.get(id)?.delete(l);
      // The box is closing (the keep, the game's end): what is unsent goes now, as a request
      // that outlives the page.
      const left = outboxes.get(id);
      if (left && unsent(left)) {
        if (left.inFlight === 0) flush(left, true);
        else sendBeforeHide(left);
      }
    };
  }, [id]);

  const write = (next: string) => {
    if (!read.current) return;
    setNote(next);
    const o = outboxFor(key, game);
    // The first typing on this page is written from the note the box opened with.
    if (o.noteBase === undefined) o.noteBase = known.get(id)?.row?.note ?? "";
    change(o, "note", next, SAVE_DELAY_MS);
  };
  const mark = (flags: { later?: boolean; dismissed?: boolean }) => {
    const o = outboxFor(key, game);
    for (const f of ["later", "dismissed"] as const) if (flags[f] !== undefined) change(o, f, flags[f], 0);
  };
  return { row, readOk: readState === "ok", readState, note, write, status, mark };
}
