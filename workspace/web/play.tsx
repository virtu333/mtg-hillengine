import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react';
import { api } from './api.ts';
import { ColorPips } from './colors.tsx';
import { useMe } from './auth.tsx';
import { Modal, useApi, useToast } from './ui.tsx';
import type { DeckSummary, Question } from './types.ts';
import { ASSIST_INFO, ASSIST_MODES, type AssistMode } from '../shared/model.ts';

/** What the Play sheet opens with. Anything left out comes from the last game. */
export interface PlayStart { deckId?: string; versionId?: string; questionId?: string }
type Mode = 'practice' | 'counted' | 'question';
type Opponent = 'teammate' | 'bot' | 'goldfish';
type Match = 'bo1' | 'bo3';
/** How much the bot infers about your hand from your plays. It never sees your cards unless 'perfect'. */
type Read = 'counts' | 'standard' | 'full' | 'perfect';
type Lists = 'open' | 'closed';

const PlayCtx = createContext<(start?: PlayStart) => void>(() => {});
export const usePlay = () => useContext(PlayCtx);

const LAST = 'play-last';
const readLast = (): { deckId?: string; mode?: Mode; questionId?: string; opponent?: Opponent; match?: Match; assist?: AssistMode; read?: Read; lists?: Lists } => { try { return JSON.parse(localStorage.getItem(LAST) ?? '{}'); } catch { return {}; } };

export function PlayProvider({ children }: { children: ReactNode }) {
  const [start, setStart] = useState<PlayStart | null>(null);
  const open = useCallback((s?: PlayStart) => setStart(s ?? {}), []);
  return (
    <PlayCtx.Provider value={open}>
      {children}
      {start && <PlaySheet start={start} onClose={() => setStart(null)} />}
    </PlayCtx.Provider>
  );
}

type Q = Question & { score: number; matchCount?: number };

function PlaySheet({ start, onClose }: { start: PlayStart; onClose: () => void }) {
  const decks = useApi<DeckSummary[]>('/decks');
  const questions = useApi<Q[]>('/questions');
  const game = useApi<{ game?: string | null }>('/meta').data?.game;
  const me = useMe();
  const toast = useToast();
  const last = useMemo(readLast, []);
  const [showGauntlet, setShowGauntlet] = useState(false);
  const [deckId, setDeckId] = useState(start.deckId ?? last.deckId);
  const [versionId, setVersionId] = useState(start.versionId);
  const [mode, setMode] = useState<Mode>(start.questionId ? 'question' : last.mode === 'question' ? 'counted' : last.mode ?? 'counted');
  const [questionId, setQuestionId] = useState(start.questionId);
  const [opponent, setOpponent] = useState<Opponent>(last.opponent ?? 'teammate');
  const [match, setMatch] = useState<Match>(last.match ?? 'bo3');
  const [assist, setAssist] = useState<AssistMode>(last.assist && ASSIST_MODES.includes(last.assist) ? last.assist : 'practice');
  const [read, setRead] = useState<Read>(last.read ?? 'standard');
  const [lists, setLists] = useState<Lists>(last.lists ?? 'open');
  const [busy, setBusy] = useState(false);

  const all = (decks.data ?? []).filter((d) => !d.archived && d.latest && d.format === 'standard');
  const ours = all.filter((d) => d.kind === 'ours').sort((a, b) => Number(b.id === last.deckId) - Number(a.id === last.deckId) || a.name.localeCompare(b.name));
  const gauntlet = all.filter((d) => d.kind === 'gauntlet').sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0));
  const deck = all.find((d) => d.id === deckId) ?? ours[0];
  const shown = showGauntlet || deck?.kind === 'gauntlet' ? [...ours, ...gauntlet] : ours;
  const builds = deck ? [{ id: deck.latest!.id, label: `Main v${deck.latest!.number}` }, ...(deck.variants ?? []).map((v) => ({ id: v.id, label: `${v.name} v${v.number}` }))] : [];
  const build = builds.find((b) => b.id === versionId) ?? builds[0];
  const open = (questions.data ?? []).filter((q) => q.status === 'open' || q.status === 'testing');
  const shownQs = [...open.slice(0, 3), ...open.filter((q, i) => i >= 3 && q.id === questionId)];

  const go = async () => {
    if (!deck || !build) return;
    // Open the tab now: a tab opened after the request returns would be blocked as a pop-up.
    const tab = window.open('', '_blank');
    setBusy(true);
    try {
      const r = await api<{ url: string | null; recorded: boolean }>('/play', { body: { versionId: build.id, mode, questionId: mode === 'question' ? questionId : undefined, opponent, match, assist: opponent === 'goldfish' ? 'practice' : assist, read, lists } });
      try { localStorage.setItem(LAST, JSON.stringify({ deckId: deck.id, mode, questionId, opponent, match, assist, read, lists })); } catch { /* storage blocked */ }
      if (r.url && tab) tab.location.href = r.url; else tab?.close();
      if (opponent === 'teammate' && !r.recorded) toast('Sign in with your own profile so this game is filed.');
      onClose();
    } catch (e: any) { tab?.close(); toast(e.message); } finally { setBusy(false); }
  };

  const Option = ({ on, onPick, title, sub }: { on: boolean; onPick: () => void; title: string; sub: string }) => (
    <button className={`opt${on ? ' on' : ''}`} onClick={onPick} aria-pressed={on}>
      <span className="radio" />
      <span className="col" style={{ gap: 2, flex: 1 }}><span>{title}</span><span className="small muted">{sub}</span></span>
    </button>
  );

  return (
    <Modal title="Play" onClose={onClose}>
      <div className="col" style={{ gap: 2 }}>
        <div className="small muted" style={{ paddingBottom: 6 }}>Deck</div>
        {shown.map((d) => (
          <button key={d.id} className={`opt${d.id === deck?.id ? ' on' : ''}`} onClick={() => { setDeckId(d.id); setVersionId(undefined); }} aria-pressed={d.id === deck?.id}>
            <span style={{ width: 62, display: 'inline-flex' }}><ColorPips colors={d.colors} /></span>
            <span className="grow" style={{ fontWeight: d.id === deck?.id ? 600 : 400 }}>{d.name}</span>
            {d.kind === 'gauntlet' && <span className="small muted">Gauntlet</span>}
          </button>
        ))}
        {gauntlet.length > 0 && deck?.kind !== 'gauntlet' && (
          <button className="link small" style={{ padding: '8px 12px', textAlign: 'left' }} onClick={() => setShowGauntlet(!showGauntlet)}>{showGauntlet ? 'Hide gauntlet decks' : 'Gauntlet decks'}</button>
        )}
      </div>
      {builds.length > 1 && (
        <div className="col" style={{ gap: 8 }}>
          <div className="small muted">Build</div>
          <div className="bar" style={{ gap: 6 }}>
            {builds.map((b) => <button key={b.id} className={`btn small ${b.id === build?.id ? 'on' : ''}`} onClick={() => setVersionId(b.id)} aria-pressed={b.id === build?.id}>{b.label}</button>)}
          </div>
        </div>
      )}
      <div className="col" style={{ gap: 8 }}>
        <div className="small muted">Opponent</div>
        <div className="bar" style={{ gap: 6 }}>
          {([['teammate', 'Teammate'], ['bot', 'Bot'], ['goldfish', 'Goldfish']] as const).map(([k, label]) => (
            <button key={k} className={`btn small ${opponent === k ? 'on' : ''}`} onClick={() => setOpponent(k)} aria-pressed={opponent === k}>{label}</button>
          ))}
          <span className="grow" />
          {([['bo1', 'One game'], ['bo3', 'Best of three']] as const).map(([k, label]) => (
            <button key={k} className={`btn small ${match === k ? 'on' : ''}`} onClick={() => setMatch(k)} aria-pressed={match === k}>{label}</button>
          ))}
        </div>
        {opponent === 'teammate' && <div className="small muted">Joins a teammate who is waiting, or opens a game and waits for one.</div>}
        {opponent !== 'teammate' && <div className="small muted">{opponent === 'bot' ? 'Against the computer.' : 'The computer keeps its hand and does nothing: practice your draws and curve.'} Not saved to the workspace.</div>}
      </div>
      {opponent === 'bot' && <div className="col" style={{ gap: 8 }}>
        <div className="small muted">Hand reading</div>
        <div className="bar" style={{ gap: 6 }}>
          {([['counts', 'Counts'], ['standard', 'Standard'], ['full', 'Full'], ['perfect', 'Sees all']] as const).map(([k, label]) => (
            <button key={k} className={`btn small ${read === k ? 'on' : ''}`} onClick={() => setRead(k)} aria-pressed={read === k}>{label}</button>
          ))}
        </div>
        {read !== 'perfect' && <div className="bar" style={{ gap: 6 }}>
          {([['open', 'Open list'], ['closed', 'Closed list']] as const).map(([k, label]) => (
            <button key={k} className={`btn small ${lists === k ? 'on' : ''}`} onClick={() => setLists(k)} aria-pressed={lists === k}>{label}</button>
          ))}
        </div>}
        <div className="small muted">{read === 'perfect' ? 'Sees your hand and both libraries, as Phase ships.' : `${lists === 'closed' ? "Knows you're on one of the team's decks, not which, and not your hand." : 'Knows your list, not your hand.'} ${read === 'counts' ? 'Reads nothing into your plays.' : read === 'full' ? 'Reads your plays and passes fully.' : 'Reads your plays and passes, cautiously.'}`}</div>
      </div>}
      {opponent !== 'goldfish' && <div className="col" style={{ gap: 8 }}>
        <div className="small muted">Table</div>
        <div className="bar" style={{ gap: 6 }}>
          {ASSIST_MODES.map((k) => (
            <button key={k} className={`btn small ${assist === k ? 'on' : ''}`} onClick={() => setAssist(k)} aria-pressed={assist === k}>{ASSIST_INFO[k].label}</button>
          ))}
        </div>
        <div className="small muted">{ASSIST_INFO[assist].line}{opponent === 'teammate' ? ' Both players get the host\'s choice.' : ''}</div>
      </div>}
      {opponent === 'teammate' && assist !== 'review' && <div className="col" style={{ gap: 2 }}>
        <div className="small muted" style={{ paddingBottom: 6 }}>Counts toward</div>
        <Option on={mode === 'practice'} onPick={() => setMode('practice')} title="Not counted" sub="Kept, but not in win rates" />
        <Option on={mode === 'counted'} onPick={() => setMode('counted')} title="Counted" sub="Goes into matchup win rates" />
        {shownQs.map((q) => (
          <Option key={q.id} on={mode === 'question' && questionId === q.id} onPick={() => { setMode('question'); setQuestionId(q.id); }} title={q.title}
            sub={`Question ${q.number}${q.owner ? ` · ${q.owner}` : ''} · ${q.matchCount ?? 0} ${q.matchCount === 1 ? 'match' : 'matches'} so far`} />
        ))}
      </div>}
      <div className="bar" style={{ borderTop: '1px solid var(--line)', paddingTop: 16 }}>
        <span className="grow small muted">{!game ? "The game client isn't set up yet." : me?.name || opponent !== 'teammate' ? '' : 'Signed in with the team password: this game will not be filed.'}</span>
        <button className="btn primary" disabled={busy || !game || !build} onClick={go}>Play</button>
      </div>
    </Modal>
  );
}
