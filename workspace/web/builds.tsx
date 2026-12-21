import type { CSSProperties } from 'react';
import type { VersionView, WLD } from './types.ts';
import { rec } from './ui.tsx';

const MAIN = '#ECE6D6';
const VARIANT_COLORS = ['#D9AE55', '#7FA6E8', '#E58A5E', '#B58ACB', '#7FC79A'];
const COL = 52, ROW = 48, PAD = 18;

export interface Line { name: string; variant?: string; color: string; owner?: string; versions: VersionView[] }

/** The deck's lines: main first, then variants, the most recently branched nearest to main so connectors don't cross. */
export function linesOf(versions: VersionView[]): Line[] {
  const byId = new Map(versions.map((v) => [v.id, v]));
  const main: Line = { name: 'Current', color: MAIN, versions: versions.filter((v) => !v.variant) };
  const names = [...new Set(versions.filter((v) => v.variant).map((v) => v.variant!))];
  const branchPoint = (n: string) => { const first = versions.find((v) => v.variant === n)!; return byId.get(first.parentId ?? '')?.number ?? 0; };
  const variants = names.sort((a, b) => branchPoint(b) - branchPoint(a)).map((n, i): Line => {
    const vs = versions.filter((v) => v.variant === n);
    return { name: n, variant: n, color: VARIANT_COLORS[i % VARIANT_COLORS.length], owner: vs[0].createdBy, versions: vs };
  });
  return [main, ...variants];
}

/**
 * A small git-style graph: one row per line, one column per version in the order they were made.
 * A variant's first version joins its parent with an elbow; "Make current" joins back up the same way.
 */
/** `finals` tags a version marked final for an event: the tag's text and its hover line. */
export function BuildTree({ versions, selected, onSelect, records, finals = {} }: { versions: VersionView[]; selected: string; onSelect: (id: string) => void; records: Record<string, WLD>; finals?: Record<string, string> }) {
  const lines = linesOf(versions);
  const order = [...versions].sort((a, b) => a.number - b.number);
  const col = new Map(order.map((v, i) => [v.id, i]));
  const row = new Map<string, number>();
  lines.forEach((l, r) => l.versions.forEach((v) => row.set(v.id, r)));
  const X = (id: string) => PAD + col.get(id)! * COL, Y = (id: string) => 30 + row.get(id)! * ROW;
  const byId = new Map(versions.map((v) => [v.id, v]));
  const colorOf = (id: string) => lines[row.get(id)!].color;
  const segs: CSSProperties[] = [];
  for (const v of versions) {
    const p = v.parentId && byId.get(v.parentId);
    if (!p) continue;
    const [xp, yp, xv, yv, c] = [X(p.id), Y(p.id), X(v.id), Y(v.id), colorOf(v.id)];
    if (yp === yv) segs.push({ left: xp, top: yv - 1, width: xv - xp, height: 2, background: c });
    else if (yv > yp) segs.push({ left: xp - 1, top: yp, width: xv - xp + 1, height: yv - yp + 1, borderLeft: `2px solid ${c}`, borderBottom: `2px solid ${c}`, borderBottomLeftRadius: 12 });
    else segs.push({ left: xp, top: yv, width: xv - xp + 1, height: yp - yv + 1, borderRight: `2px solid ${c}`, borderBottom: `2px solid ${c}`, borderBottomRightRadius: 12 });
  }
  return (
    <div style={{ display: 'flex', minWidth: 0, maxWidth: '100%' }}>
      <div className="col" style={{ gap: 0, width: 140, flexShrink: 0 }}>
        {lines.map((l) => (
          <div key={l.name} style={{ height: ROW, display: 'flex', flexDirection: 'column', justifyContent: 'center', paddingTop: 12 }}>
            <span style={{ fontWeight: 500, color: l.color, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{l.name}</span>
            {l.owner && <span className="small muted">{l.owner}</span>}
          </div>
        ))}
      </div>
      <div style={{ overflowX: 'auto', minWidth: 0 }}>
        <div className="tree" style={{ width: PAD * 2 + (order.length - 1) * COL + (Object.keys(finals).length ? 48 : 0), height: lines.length * ROW + 12 }}>
          {segs.map((st, i) => <div key={i} style={{ position: 'absolute', boxSizing: 'border-box', ...st }} />)}
          {order.map((v) => {
            const on = v.id === selected, c = colorOf(v.id), r = records[v.id];
            return (
              <span key={v.id}>
                <button className="node" aria-label={`v${v.number}${v.variant ? ` ${v.variant}` : ''}`} aria-pressed={on} onClick={() => onSelect(v.id)}
                  title={r ? rec(r) : undefined}
                  style={{ left: X(v.id), top: Y(v.id), background: on ? 'var(--ground)' : c, border: on ? `4px solid ${c}` : 'none', boxSizing: 'border-box' }} />
                <span className="vn" style={{ left: X(v.id), top: Y(v.id) - 26, color: on ? 'var(--ink)' : undefined, fontWeight: on ? 600 : 400 }}>v{v.number}</span>
                {finals[v.id] && <span className="final-tag" title={finals[v.id]} style={{ left: X(v.id) + 12, top: Y(v.id) - 10 }}>Final</span>}
              </span>
            );
          })}
        </div>
      </div>
    </div>
  );
}
