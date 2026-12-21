import type { SimCell } from '../../shared/sim.ts';
import { fmtDate, pct } from '../ui.tsx';

/** How a simulated result was made, and anything about it to be careful with. */
export function SimNotes({ c }: { c: SimCell }) {
  const s = c.study;
  const unresolved = s.unresolved.unfinished + s.unresolved.engineErrors;
  const control = (x?: boolean) => (x === undefined ? 'not run' : x ? 'passed' : 'failed');
  return (
    <div className="col small" style={{ gap: 8 }}>
      <div className="muted">{s.label === 'exploratory simulation' ? 'Rough simulation' : s.label}, {s.unit === 'game1' ? 'game 1 only' : 'best of three'}. {c.pilot} vs {c.oppPilot}. {fmtDate(s.receivedAt)}.</div>
      <div>
        {s.unit === 'bo3' && (s.board && s.board.mode !== 'none'
          ? <>
            <div>Sideboarding: this deck {plain(c.board.me, c.boardNotes?.me) ?? 'unknown'}; opponent {plain(c.board.opp, c.boardNotes?.opp) ?? 'unknown'}.</div>
            {(c.boardNotes?.me || c.boardNotes?.opp) && <div style={{ color: 'var(--bad)' }}>Not the guide as written. {c.boardNotes.me && `This deck: ${c.boardNotes.me}.`} {c.boardNotes.opp && `Opponent: ${c.boardNotes.opp}.`}</div>}
          </>
          : <div>Nobody sideboarded: games 2 and 3 are main-deck games.</div>)}
        <div>Controls: this deck {control(c.controls.me)}, opponent {control(c.controls.opp)}.</div>
        {s.replayCheck.startsWith('FAILED') && <div style={{ color: 'var(--bad)' }}>Replay check {s.replayCheck}.</div>}
        {s.replayCheck.startsWith('skipped') && <div className="muted">Not replayed to check.</div>}
        {unresolved > 0 && <div>{unresolved} {s.unit === 'bo3' ? 'matches' : 'games'} ended without a result; the win rate could be {pct(c.flipped ? 1 - s.unresolvedRange[1] : s.unresolvedRange[0])}–{pct(c.flipped ? 1 - s.unresolvedRange[0] : s.unresolvedRange[1])}.</div>}
        {c.unverified + c.oppUnverified > 0 && <div>Unverified cards: {c.unverified} in this deck, {c.oppUnverified} in the opponent's.</div>}
        <div className="muted">{s.engine.name} {s.engine.version.slice(0, 9)} · {s.pairs * 2} {s.unit === 'bo3' ? 'matches' : 'games'} from seed {s.baseSeed} · {s.meanTurns.toFixed(1)} turns a game · {s.digest.slice(0, 12)}</div>
      </div>
    </div>
  );
}

/** A plan's summary without the note hillsim appends to it, when the note is shown on its own. */
const plain = (summary?: string, note?: string) => (summary && note && summary.endsWith(` (note: ${note})`) ? summary.slice(0, -` (note: ${note})`.length) : summary);
