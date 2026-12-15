import { useState } from 'react';
import { useApi } from './ui.tsx';

export interface TableReportRow {
  id: string;
  kind: 'hang' | 'player';
  player: string;
  key?: string;
  prompt?: string;
  waited?: number;
  table: 'new' | 'phase' | 'workspace';
  page?: string;
  note?: string;
  turn?: number;
  step?: string;
  log?: string[];
  client?: string;
  mode?: string;
  createdAt: string;
  /** The game's decision log, when it was recorded: opens the blind review picker. */
  recordId?: string;
  matchId?: string;
  sessionId?: string;
}

const when = (iso: string) => new Date(iso).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
/** "PreCombatMain" -> "pre combat main". */
const words = (s: string) => s.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase();
const SHOWN = 20;

/** Problems reported from the game table (players' notes and the hang watchdog) and workspace feedback. Admins only. */
export function TableReports() {
  const { data } = useApi<TableReportRow[]>('/table-reports');
  const [open, setOpen] = useState<string>();
  const [all, setAll] = useState(false);
  if (!data) return null;
  const rows = all ? data : data.slice(0, SHOWN);
  return (
    <div className="card" style={{ flex: '1 1 100%' }}>
      <h2>Reports</h2>
      {!data.length ? <div className="muted small">Nothing reported yet.</div> : (
        <table className="t"><tbody>{rows.map((r) => {
          const game = r.table === 'workspace' ? '' : [r.key, r.turn != null ? `turn ${r.turn}` : '', r.step ? words(r.step) : ''].filter(Boolean).join(' · ');
          return [
            <tr key={r.id} className="click" onClick={() => setOpen(open === r.id ? undefined : r.id)}>
              <td className="small muted" style={{ width: 120 }}>{when(r.createdAt)}</td>
              <td style={{ width: 110 }}>{r.player}</td>
              <td>{r.kind === 'player' ? r.note : <span className="muted">Stuck on {r.prompt}{r.waited != null ? ` for ${r.waited} s` : ''}</span>}</td>
              <td className="small muted">{r.table === 'workspace' ? <a href={r.page?.startsWith('#/') ? r.page : '#/'}>{r.page?.replace(/^#\//, '') || 'workspace'}</a> : game || (r.mode ? `${r.mode} game` : '')}</td>
              <td className="small" style={{ textAlign: 'right', whiteSpace: 'nowrap' }} onClick={(e) => e.stopPropagation()}>
                {r.recordId && <a href={`#/review/new/${encodeURIComponent(r.recordId)}`}>Decisions</a>}
                {r.sessionId && <a href={`#/sessions/${r.sessionId}`} style={{ marginLeft: 12 }}>Match</a>}
              </td>
            </tr>,
            open === r.id && (
              <tr key={`${r.id}-more`}>
                <td colSpan={5} className="small">
                  <div className="muted" style={{ marginBottom: 6 }}>
                    {[r.prompt && r.kind === 'player' ? `Prompt: ${r.prompt}` : '', r.table === 'workspace' ? 'Workspace' : `Table: ${r.table}`, r.mode ? `Mode: ${r.mode}` : '', r.client ? `Client: ${r.client}` : ''].filter(Boolean).join(' · ')}
                  </div>
                  {r.table === 'workspace' ? null : r.log?.length
                    ? <div style={{ fontFamily: 'monospace', whiteSpace: 'pre-wrap', maxHeight: 320, overflow: 'auto' }}>{r.log.join('\n')}</div>
                    : <div className="muted">No log sent.</div>}
                </td>
              </tr>
            ),
          ];
        })}</tbody></table>
      )}
      {data.length > SHOWN && !all && <button className="link small" style={{ marginTop: 8 }} onClick={() => setAll(true)}>Show all {data.length}</button>}
    </div>
  );
}
