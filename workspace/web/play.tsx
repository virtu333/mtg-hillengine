import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { api } from './api.ts';
import { goToGame } from './launch.ts';
import { ColorPips } from './colors.tsx';
import { MeCtx, useMe } from './auth.tsx';
import { Avatar } from './people.tsx';
import { Modal, Term, useApi, useToast } from './ui.tsx';
import type { DeckSummary, Question } from './types.ts';
import { FormatDot, FormatMenu, formatName, useFormat } from './format.tsx';
import { gapLine } from '../shared/cardGaps.ts';
import { ASSIST_INFO, ASSIST_MODES, isFocus, questionFormat, type AssistMode, type GameInProgress, type ListPolicy, type LobbyEntry } from '../shared/model.ts';

/** What the Play sheet opens with. Anything left out comes from the last game. `joinId` opens a lobby game to join. */
export interface PlayStart { deckId?: string; versionId?: string; questionId?: string; joinId?: string; /** The deck the bot plays, if the player picks the bot. */ botDeckId?: string }
type Mode = 'practice' | 'counted' | 'question';
type Opponent = 'teammate' | 'bot' | 'goldfish';
type Match = 'bo1' | 'bo3';
/** How the bot plays. Either way it never sees your hand or library. */
type Style = 'strongest' | 'typical';

const PlayCtx = createContext<(start?: PlayStart) => void>(() => {});
export const usePlay = () => useContext(PlayCtx);

const LobbyCtx = createContext<{ games: LobbyEntry[]; inProgress: GameInProgress[]; refresh: () => void }>({ games: [], inProgress: [], refresh: () => {} });
/** Teammate games waiting for an opponent (and the player's own), polled while the workspace is open. */
export const useLobby = () => useContext(LobbyCtx);

const LOBBY_POLL_MS = 15_000;
const JOIN_OPENING_POLL_MS = 2_000;

const LAST = 'play-last';
const readLast = (): { deckId?: string; mode?: Mode; questionId?: string; opponent?: Opponent; match?: Match; assist?: AssistMode; style?: Style; lists?: ListPolicy; botDeckId?: string } => { try { return JSON.parse(localStorage.getItem(LAST) ?? '{}'); } catch { return {}; } };
const saveLast = (patch: Record<string, unknown>) => { try { localStorage.setItem(LAST, JSON.stringify({ ...readLast(), ...patch })); } catch { /* storage blocked */ } };

/** "Best of three · Counted · table help on", as the lobby shows a game. */
export function lobbySettings(g: Pick<LobbyEntry, 'match' | 'mode' | 'assist' | 'question'>): string {
  const counts = g.mode === 'counted' ? 'Counted' : g.mode === 'question' ? (g.question ? `Question ${g.question.number}` : 'A question') : 'Not counted';
  return `${g.match === 'bo1' ? 'One game' : 'Best of three'} · ${counts} · table help ${ASSIST_INFO[g.assist].label.toLowerCase()}`;
}
export function waited(createdAt: string): string {
  const minutes = Math.floor((Date.now() - Date.parse(createdAt)) / 60_000);
  return minutes < 1 ? 'just now' : `${minutes} min`;
}
function startedAgo(iso: string): string {
  const minutes = Math.floor((Date.now() - Date.parse(iso)) / 60_000);
  if (minutes < 1) return 'just now';
  return minutes < 60 ? `${minutes} min ago` : `${Math.floor(minutes / 60)} h ago`;
}
/** Without focus decks, how many of the most played decks the Play sheet lists before "All decks". */
const TOP_META = 6;
const LISTS_TIP = "Open: you each know the other's list and can look at it while sideboarding. Closed: you don't, as at a tournament.";
const inviteLink = (id: string) => `${window.location.origin}${window.location.pathname}#/join/${id}`;

function useLobbyPoll() {
  const ctx = useContext(MeCtx);
  const on = !!ctx.meta?.game && !!ctx.me?.name;
  const toast = useToast();
  const [games, setGames] = useState<LobbyEntry[]>([]);
  const [inProgress, setInProgress] = useState<GameInProgress[]>([]);
  const joiners = useRef(new Map<string, string | undefined>());
  const refresh = useCallback(() => {
    if (!on) return;
    api<LobbyEntry[]>('/lobby').then((list) => {
      // The host hears when a teammate takes the seat, in case the game tab is in the background.
      for (const g of list) {
        if (g.mine && g.joiner && joiners.current.has(g.id) && joiners.current.get(g.id) !== g.joiner) toast(`${g.joiner} is joining your game.`);
        if (g.mine) joiners.current.set(g.id, g.joiner);
      }
      setGames(list);
    }).catch(() => { /* keep the last list */ });
    api<GameInProgress[]>('/lobby/in-progress').then(setInProgress).catch(() => { /* keep the last list */ });
  }, [on, toast]);
  useEffect(() => {
    if (!on) { setGames([]); setInProgress([]); return; }
    refresh();
    const timer = window.setInterval(() => { if (document.visibilityState === 'visible') refresh(); }, LOBBY_POLL_MS);
    const onVisible = () => { if (document.visibilityState === 'visible') refresh(); };
    document.addEventListener('visibilitychange', onVisible);
    return () => { window.clearInterval(timer); document.removeEventListener('visibilitychange', onVisible); };
  }, [on, refresh]);
  return useMemo(() => ({ games, inProgress, refresh }), [games, inProgress, refresh]);
}

export function PlayProvider({ children }: { children: ReactNode }) {
  const [start, setStart] = useState<PlayStart | null>(null);
  const open = useCallback((s?: PlayStart) => setStart(s ?? {}), []);
  const lobby = useLobbyPoll();
  return (
    <LobbyCtx.Provider value={lobby}>
      <PlayCtx.Provider value={open}>
        {children}
        {start && <PlaySheet key={start.joinId ?? ''} start={start} onClose={() => setStart(null)} />}
      </PlayCtx.Provider>
    </LobbyCtx.Provider>
  );
}

/** Where an invite link's game waits while the player signs in. */
export const JOIN_KEY = 'join-after-sign-in';

/** Opened from an invite link (#/join/<id>): the Play sheet on that game, over the home page. */
export function JoinLink({ id }: { id: string }) {
  const play = usePlay();
  useEffect(() => {
    try { sessionStorage.removeItem(JOIN_KEY); } catch { /* storage blocked */ }
    play({ joinId: id });
    window.history.replaceState(null, '', '#/home');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
  }, [id, play]);
  return null;
}

/** Your own unfinished game shows on every page; a waiting teammate shows on Home (elsewhere the menu says so). */
export function LobbyStrip({ page }: { page: string }) {
  const { games, inProgress } = useLobby();
  const play = usePlay();
  const { meta } = useContext(MeCtx);
  const { format } = useFormat();
  const others = games.filter((g) => !g.mine && g.state === 'waiting');
  const mine = inProgress[0];
  if (mine && meta?.game) {
    return (
      <div className="lobby-strip">
        <span className="dot" aria-hidden="true" />
        <span className="grow"><b>Your game with {mine.opponent} isn't finished</b><span className="muted"> · {lobbySettings(mine)} · started {startedAgo(mine.startedAt)}</span></span>
        <a className="btn small primary" href={`${meta.game.replace(/\/+$/, '')}/start?resume=${encodeURIComponent(mine.code)}`}>Rejoin</a>
      </div>
    );
  }
  if (!others.length || page !== 'home') return null;
  const g = others[0];
  return (
    <div className="lobby-strip">
      <Avatar name={g.host} size={34} />
      <span className="grow"><b>{g.host} is waiting for a game</b> <span className="muted">{g.format !== format ? `${formatName(g.format)} · ` : ''}{g.deck?.name ?? 'Closed list'} · {lobbySettings(g)} · {waited(g.createdAt)}</span></span>
      <button className="btn small primary" onClick={() => play({ joinId: g.id })}>Join<span className="wide-only">&nbsp;{g.host}</span></button>
      {others.length > 1 && <button className="link small" onClick={() => play()}>+{others.length - 1} more</button>}
    </div>
  );
}

/**
 * One lobby game, kept fresh while the join view is open. An invite link can beat the host's game tab:
 * the game is "opening" until that tab checks in, so look again soon then, and slowly otherwise.
 * The next look is set only once the last answer is in, so a slow answer is never dropped for a newer request.
 */
function useLobbyGame(id: string | undefined) {
  const [state, setState] = useState<{ id?: string; data?: LobbyEntry; error?: string }>({});
  useEffect(() => {
    if (!id) return;
    let live = true;
    let timer: number | undefined;
    let opening = false;
    const look = () => {
      api<LobbyEntry>(`/lobby/${id}`)
        .then((data) => { if (live) { opening = data.state === 'opening'; setState({ id, data }); } })
        .catch((e: any) => { if (live) setState((s) => (s.id === id ? { ...s, error: e.message } : { id, error: e.message })); })
        .finally(() => { if (live) timer = window.setTimeout(look, opening ? JOIN_OPENING_POLL_MS : LOBBY_POLL_MS); });
    };
    look();
    return () => { live = false; window.clearTimeout(timer); };
  }, [id]);
  return state.id === id ? state : {};
}

type Q = Question & { score: number; matchCount?: number };

function PlaySheet({ start, onClose }: { start: PlayStart; onClose: () => void }) {
  const decks = useApi<DeckSummary[]>('/decks');
  const questions = useApi<Q[]>('/questions');
  const game = useApi<{ game?: string | null }>('/meta').data?.game;
  const me = useMe();
  const toast = useToast();
  const lobby = useLobby();
  const last = useMemo(readLast, []);
  const { format: navFormat, setFormat } = useFormat();
  const [showAll, setShowAll] = useState(false);
  const [deckId, setDeckId] = useState(start.deckId ?? last.deckId);
  const [versionId, setVersionId] = useState(start.versionId);
  // Unset until the player picks one: `mode` below is what the match does then.
  const [picked, setMode] = useState<Mode | undefined>(start.questionId ? 'question' : undefined);
  const [questionId, setQuestionId] = useState(start.questionId);
  const [opponent, setOpponent] = useState<Opponent>(start.joinId ? 'teammate' : last.opponent ?? 'teammate');
  const [match, setMatch] = useState<Match>(last.match ?? 'bo3');
  const [assist, setAssist] = useState<AssistMode>(last.assist && ASSIST_MODES.includes(last.assist) ? last.assist : 'practice');
  const [style, setStyle] = useState<Style>(last.style ?? 'strongest');
  const [lists, setLists] = useState<ListPolicy>(last.lists ?? 'open');
  const [botDeckId, setBotDeckId] = useState(start.botDeckId ?? last.botDeckId ?? '');
  const [joinId, setJoinId] = useState(start.joinId);
  const [busy, setBusy] = useState(false);
  // The game to join, fresh: an invite link may name one that has started since.
  const joining = useLobbyGame(joinId);
  const target = joinId ? joining.data : undefined;
  const opening = target?.state === 'opening';
  // Joining plays in the host's format; otherwise the sheet follows the format switch.
  const format = joinId ? target?.format ?? navFormat : navFormat;
  const pickFormat = (f: string) => { if (f === navFormat) return; setFormat(f); setDeckId(undefined); setVersionId(undefined); setMode(undefined); };

  useEffect(() => { lobby.refresh(); }, [lobby.refresh]);

  const all = (decks.data ?? []).filter((d) => !d.archived && d.latest && d.format === format);
  // Focus decks first, the one played last on top; the rest by meta share, a tap away.
  const focus = all.filter(isFocus).sort((a, b) => Number(b.id === last.deckId) - Number(a.id === last.deckId) || a.name.localeCompare(b.name));
  const rest = all.filter((d) => !isFocus(d)).sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0) || a.name.localeCompare(b.name));
  const deck = all.find((d) => d.id === deckId) ?? focus[0] ?? rest[0];
  // With no focus decks (a new format), the most played few come first.
  const first = focus.length ? focus : rest.slice(0, TOP_META);
  const shown = showAll || first.length === all.length || (deck && !first.includes(deck)) ? [...focus, ...rest] : first;
  const builds = deck ? [{ id: deck.latest!.id, label: `Current v${deck.latest!.number}`, gaps: deck.latest!.gaps }, ...(deck.variants ?? []).map((v) => ({ id: v.id, label: `${v.name} v${v.number}`, gaps: v.gaps }))] : [];
  const build = builds.find((b) => b.id === versionId) ?? builds[0];
  // Standard starts as the last game did. Elsewhere a game counts unless a list has cards that may not work right.
  const mode: Mode = picked ?? (format !== 'standard' ? (build?.gaps?.length ? 'practice' : 'counted') : last.mode === 'question' ? 'counted' : last.mode ?? 'counted');
  const auto = !picked && format !== 'standard';
  const open = (questions.data ?? []).filter((q) => (q.status === 'open' || q.status === 'testing') && questionFormat(q) === format);
  const shownQs = [...open.slice(0, 3), ...open.filter((q, i) => i >= 3 && q.id === questionId)];
  const waiting = lobby.games.filter((g) => !g.mine && g.state === 'waiting');
  const mine = lobby.games.find((g) => g.mine);
  const signedIn = !!me?.name;

  /** Open the game tab before the request: one opened after it returns is blocked as a pop-up. */
  const launch = async (body: Record<string, unknown>, after: () => void) => {
    if (!deck || !build) return;
    const tab = window.open('', '_blank');
    setBusy(true);
    try {
      const r = await api<{ url: string | null; recorded: boolean }>('/play', { body: { versionId: build.id, ...body } });
      after();
      // A blocked pop-up: this tab goes to the game instead.
      if (goToGame(tab, r.url, window.location) !== 'here') onClose();
    } catch (e: any) { tab?.close(); toast(e.message); lobby.refresh(); } finally { setBusy(false); }
  };
  // Closed lists mean "one of the team's decks", which only Standard has.
  const listsFor = format === 'standard' ? lists : 'open';
  // The bot plays the chosen deck's current list, or a random team deck.
  const botDeck = all.find((d) => d.id === botDeckId);
  const playSolo = () => launch(
    { opponent, match, assist: opponent === 'goldfish' ? 'practice' : assist, style, lists: listsFor, ...(opponent === 'bot' && botDeck ? { botVersionId: botDeck.latest!.id } : {}) },
    () => saveLast({ deckId: deck?.id, opponent, match, assist, style, lists, botDeckId: botDeck?.id ?? '' }),
  );
  const host = () => launch({ opponent: 'teammate', host: true, match, assist, lists: listsFor, mode, modeAuto: auto, questionId: mode === 'question' ? questionId : undefined }, () => {
    saveLast({ deckId: deck?.id, ...(format === 'standard' ? { mode, questionId } : {}), opponent, match, assist, lists });
    lobby.refresh();
  });
  const join = () => launch({ opponent: 'teammate', join: joinId }, () => { saveLast({ deckId: deck?.id, opponent: 'teammate' }); if (format !== navFormat) setFormat(format); lobby.refresh(); });
  const stop = async (id: string) => { try { await api(`/lobby/${id}`, { method: 'DELETE' }); } catch (e: any) { toast(e.message); } lobby.refresh(); };
  const copy = (id: string) => { void navigator.clipboard?.writeText(inviteLink(id)).then(() => toast('Invite link copied.'), () => toast(inviteLink(id))); };

  const Option = ({ on, onPick, title, sub }: { on: boolean; onPick: () => void; title: string; sub: string }) => (
    <button className={`opt${on ? ' on' : ''}`} onClick={onPick} aria-pressed={on}>
      <span className="radio" />
      <span className="col" style={{ gap: 2, flex: 1 }}><span>{title}</span><span className="small muted">{sub}</span></span>
    </button>
  );
  const Seg = <K extends string>({ value, set, opts }: { value: K; set: (k: K) => void; opts: readonly (readonly [K, string])[] }) => (
    <div className="bar" style={{ gap: 6 }}>
      {opts.map(([k, label]) => <button key={k} className={`btn small ${value === k ? 'on' : ''}`} onClick={() => set(k)} aria-pressed={value === k}>{label}</button>)}
    </div>
  );

  const deckPicker = (label: string) => (
    <>
      <div className="col" style={{ gap: 2 }}>
        <div className="small muted" style={{ paddingBottom: 6 }}>{label}</div>
        {shown.map((d) => (
          <button key={d.id} className={`opt${d.id === deck?.id ? ' on' : ''}`} onClick={() => { setDeckId(d.id); setVersionId(undefined); }} aria-pressed={d.id === deck?.id}>
            <span style={{ minWidth: 62, display: 'inline-flex' }}><ColorPips colors={d.colors} /></span>
            <span className="grow" style={{ fontWeight: d.id === deck?.id ? 600 : 400 }}>{d.name}</span>
          </button>
        ))}
        {first.length < all.length && !(deck && !first.includes(deck)) && (
          <button className="link small" style={{ padding: '8px 12px', textAlign: 'left' }} onClick={() => setShowAll(!showAll)}>{showAll ? (focus.length ? 'Focus decks only' : 'Fewer decks') : 'All decks'}</button>
        )}
      </div>
      {builds.length > 1 && (
        <div className="bar" style={{ gap: 6 }}>
          <span className="small muted" style={{ width: 70 }}><Term tip="Current is the deck's default list. The others are variants.">Version</Term></span>
          {builds.map((b) => <button key={b.id} className={`btn small ${b.id === build?.id ? 'on' : ''}`} onClick={() => setVersionId(b.id)} aria-pressed={b.id === build?.id}>{b.label}</button>)}
        </div>
      )}
      {!!build?.gaps?.length && <div className="small warn">{gapLine(build.gaps.map((name) => ({ name, why: '' })))}</div>}
      {decks.data && !all.length && <div className="small muted">No {formatName(format)} decks with a list yet.</div>}
    </>
  );

  if (joinId) {
    const open = target && (target.state === 'waiting' || target.state === 'opening' || (target.state === 'joining' && target.joiner === me?.name));
    const why = !target ? (joining.error ?? 'Looking for the game…')
      : target.mine ? "That's your own game."
      : target.state === 'started' ? `${target.host}'s game has started.`
      : target.state === 'joining' ? `${target.joiner} is joining ${target.host}'s game.`
      : !open ? `${target.host}'s game is no longer open.` : '';
    return (
      <Modal title={target ? `Join ${target.host}'s game` : 'Join a game'} onClose={onClose}>
        {!start.joinId && <button className="link small" style={{ alignSelf: 'flex-start' }} onClick={() => setJoinId(undefined)}>← All games</button>}
        {target && open && !target.mine ? (
          <>
            <div className="lobby-summary">
              <div style={{ fontWeight: 600 }}>{target.format !== 'standard' && <><FormatDot format={target.format} /> {formatName(target.format)} · </>}{lobbySettings(target)} · {target.lists === 'closed' ? 'Closed lists' : 'Open lists'}</div>
              <div className="small muted">{target.deck ? `${target.host} plays ${target.deck.name}. ` : ''}The match uses {target.host}'s settings.</div>
            </div>
            {deckPicker('Your deck')}
            {target.modeAuto && !!build?.gaps?.length && <div className="small muted">With this list the match won't count.</div>}
            <div className="bar" style={{ borderTop: '1px solid var(--line)', paddingTop: 16 }}>
              <span className="grow small muted">{!signedIn ? 'Sign in with your own profile to join.' : opening ? `Waiting for ${target.host} to open the game…` : ''}</span>
              <button className="btn primary" disabled={busy || opening || !game || !build || !signedIn} onClick={join}>Join</button>
            </div>
          </>
        ) : (
          <div className="bar"><span className="grow muted">{why}</span>{start.joinId && <button className="btn" onClick={() => setJoinId(undefined)}>See open games</button>}</div>
        )}
      </Modal>
    );
  }

  const teammate = opponent === 'teammate';
  return (
    <Modal title="Play" onClose={onClose} aside={<FormatMenu value={format} onChange={pickFormat} />}>
      <Seg value={opponent} set={setOpponent} opts={[['teammate', 'Teammate'], ['bot', 'Bot'], ['goldfish', 'Goldfish']]} />
      {teammate && (mine || waiting.length > 0) && (
        <div className="col" style={{ gap: 8 }}>
          {mine && (
            <div className="lobby-row">
              <div className="grow col" style={{ gap: 3 }}>
                <div><b>Your game</b><span className="muted"> · {mine.deck?.name}</span></div>
                <div className="small muted">{mine.state === 'joining' ? `${mine.joiner} is joining` : mine.state === 'opening' ? 'Opening in the game tab…' : `Waiting · ${lobbySettings(mine)}`}</div>
              </div>
              <button className="btn small" onClick={() => copy(mine.id)}>Copy link</button>
              <button className="btn small ghost" onClick={() => void stop(mine.id)}>Stop</button>
            </div>
          )}
          {waiting.length > 0 && <div className="small muted">Waiting for an opponent</div>}
          {waiting.map((g) => {
            // A game in another format stays joinable; joining moves the sheet and the switch to its format.
            const other = g.format !== format;
            return (
              <div key={g.id} className={`lobby-row${other ? ' other-format' : ''}`}>
                <div className="grow col" style={{ gap: 3 }}>
                  <div>{other && <><FormatDot format={g.format} /> </>}<b>{g.host}</b><span className="muted"> · {g.deck?.name ?? 'Closed list'}</span></div>
                  <div className="small muted">{other ? `${formatName(g.format)} · ` : ''}{lobbySettings(g)}</div>
                </div>
                <span className="small muted" style={{ whiteSpace: 'nowrap' }}>{waited(g.createdAt)}</span>
                <button className={`btn small${other ? '' : ' primary'}`} onClick={() => { if (other) pickFormat(g.format); setJoinId(g.id); }}>{other ? `Join in ${formatName(g.format)}` : 'Join'}</button>
              </div>
            );
          })}
          <div className="lobby-or small muted">or host a game</div>
        </div>
      )}
      {deckPicker('Deck')}
      <div className="play-grid">
        <span className="small muted">Match</span>
        <Seg value={match} set={setMatch} opts={[['bo1', 'One game'], ['bo3', 'Best of three']]} />
        {opponent === 'bot' && <>
          <span className="small muted">Bot</span>
          <div className="col" style={{ gap: 6 }}>
            <select className="select" aria-label="Bot deck" value={botDeck?.id ?? ''} onChange={(e) => setBotDeckId(e.target.value)}>
              <option value="">{format === 'standard' ? 'Random deck' : `Random ${formatName(format)} deck`}</option>
              {[...focus, ...rest].map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
            </select>
            <Seg value={style} set={setStyle} opts={[['strongest', 'Strongest'], ['typical', 'Typical player']]} />
            <span className="small muted">{`${listsFor === 'closed' ? "Knows you're on one of the team's decks, not which, and not your hand." : 'Knows your list, not your hand.'} ${style === 'typical' ? 'Plays and reads your hand like a typical tournament player.' : 'Plays as well as it can and reads your hand from your plays.'}`}</span>
          </div>
        </>}
        {opponent !== 'goldfish' && <>
          <span className="small muted">Table help</span>
          <div className="col" style={{ gap: 6 }}>
            <Seg value={assist} set={setAssist} opts={ASSIST_MODES.map((k) => [k, ASSIST_INFO[k].label] as const)} />
            <span className="small muted">{ASSIST_INFO[assist].line}</span>
          </div>
        </>}
        {(teammate || opponent === 'bot') && format === 'standard' && <>
          <span className="small muted"><Term tip={LISTS_TIP}>Lists</Term></span>
          <Seg value={lists} set={setLists} opts={[['open', 'Open'], ['closed', 'Closed']]} />
        </>}
        {teammate && assist !== 'review' && <>
          <span className="small muted">Counts</span>
          <div className="col" style={{ gap: 6 }}>
            <Seg value={mode === 'question' ? 'question' as const : mode} set={(k) => { if (k !== 'question') setMode(k); }}
              opts={[['practice', 'Not counted'], ['counted', 'Counted'], ...(mode === 'question' ? [['question', 'A question'] as const] : [])]} />
            <span className="small muted">{mode === 'counted' ? (auto ? "Goes into matchup win rates, unless your opponent's list has cards that may not work right." : 'Goes into matchup win rates.') : mode === 'practice' ? 'Kept, but not in win rates.' : 'Counts toward the question below.'}{shownQs.length > 0 && mode !== 'question' ? ' Or pick a question below.' : ''}</span>
          </div>
        </>}
      </div>
      {teammate && assist !== 'review' && (mode === 'question' || shownQs.length > 0) && <div className="col" style={{ gap: 2 }}>
        {shownQs.map((q) => (
          <Option key={q.id} on={mode === 'question' && questionId === q.id} onPick={() => { setMode('question'); setQuestionId(q.id); }} title={q.title}
            sub={`Question ${q.number}${q.owner ? ` · ${q.owner}` : ''} · ${q.matchCount ?? 0} ${q.matchCount === 1 ? 'match' : 'matches'} so far`} />
        ))}
      </div>}
      <div className="bar modal-foot">
        <span className="grow small muted">
          {!game ? "The game client isn't set up yet."
            : teammate ? (!signedIn ? 'Sign in with your own profile to host or join.' : mine ? 'Hosting again closes your open game.' : 'Teammates see your game here until someone joins.')
            : opponent === 'bot' ? 'Against the computer. Not saved to the workshop.' : 'The computer keeps its hand and does nothing. Not saved.'}
        </span>
        {teammate
          ? <button className="btn primary" disabled={busy || !game || !build || !signedIn} onClick={host}>Host</button>
          : <button className="btn primary" disabled={busy || !game || !build} onClick={playSolo}>Play</button>}
      </div>
    </Modal>
  );
}
