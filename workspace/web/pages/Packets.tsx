import { useState } from 'react';
import { api } from '../api.ts';
import { transition, type GuideBranch, type GuideResult } from '../../shared/guide.ts';
import type { DeckLists } from '../../shared/decklist.ts';
import { Explainer, fmtDate, go, Hint, Modal, Term, useApi } from '../ui.tsx';
import type { GuideView, Packet, VersionRef, VersionView } from '../types.ts';

type PacketRow = Packet & { superseded: boolean };
type PacketFull = PacketRow & { version: VersionView; deck: { name: string }; compiled: GuideResult | null };

export function PacketsPage({ id }: { id?: string }) {
  return id ? <PacketView id={id} /> : <PacketList />;
}

const RELEASE_TIP = 'A release freezes the packet. Changes go out as a new release.';

function PacketList() {
  const { data } = useApi<PacketRow[]>('/packets');
  const [creating, setCreating] = useState(false);
  const live = (data ?? []).filter((p) => !p.superseded);
  return (
    <>
      <div className="bar"><h1>Packets</h1><div className="grow" /><Hint tip="The exact 75, the sideboard guide, keeps and risks for one pilot at one event."><button className="btn primary" onClick={() => setCreating(true)}>New packet</button></Hint></div>
      {data && !live.length && (
        <Explainer title="What each pilot takes to a tournament.">
          A packet holds the exact 75, the sideboard guide for that build, hands to keep, and the risks. Releasing it freezes everything, so the list a pilot printed is the list they play. Changes go out as a new release.
        </Explainer>
      )}
      {!!live.length && (
        <div className="card scroll" style={{ padding: '8px 20px', maxWidth: 900 }}>
          <table className="t">
            <thead><tr><th>Event</th><th style={{ width: '18%' }}>Pilot</th><th style={{ width: '14%' }}>Date</th><th style={{ width: '12%' }}><Term tip={RELEASE_TIP}>Release</Term></th></tr></thead>
            <tbody>{live.map((p) => <tr key={p.id} className="click" onClick={() => go('packets', p.id)}><td>{p.event}</td><td>{p.pilot}</td><td>{p.date ? fmtDate(p.date) : ''}</td><td>{p.release}</td></tr>)}</tbody>
          </table>
        </div>
      )}
      {creating && <PacketForm onClose={() => setCreating(false)} />}
    </>
  );
}

/** `event` starts a packet for a tracked event: its name, date and id are filled in. */
export function PacketForm({ base, event, pilot, onClose }: { base?: PacketFull; event?: { id: string; name: string; start: string }; pilot?: string; onClose: () => void }) {
  const versions = useApi<VersionRef[]>('/versions');
  const guides = useApi<GuideView[]>('/guides');
  const [f, setF] = useState({ event: base?.event ?? event?.name ?? '', date: base?.date ?? event?.start ?? '', pilot: base?.pilot ?? pilot ?? '', deckVersionId: base?.deckVersionId ?? '', guideId: base?.guideId ?? '', hardKeeps: base?.hardKeeps ?? '', risks: base?.risks ?? '', minorityView: base?.minorityView ?? '' });
  const [err, setErr] = useState('');
  const set = (patch: Partial<typeof f>) => setF((x) => ({ ...x, ...patch }));
  const ours = [...(versions.data ?? [])].sort((a, b) => Number(b.focus) - Number(a.focus) || Number(b.latest) - Number(a.latest) || a.deckName.localeCompare(b.deckName) || b.number - a.number);
  const vid = f.deckVersionId || ours[0]?.id || '';
  const guideOptions = (guides.data ?? []).filter((g) => g.deckVersionId === vid && g.frozen);
  const save = async () => {
    setErr('');
    try {
      const p = await api<Packet>('/packets', { body: { ...f, deckVersionId: vid, guideId: f.guideId || undefined, lineage: base?.lineage, eventId: base?.eventId ?? event?.id } });
      onClose(); go('packets', p.id);
    } catch (e: any) { setErr(e.message); }
  };
  return (
    <Modal title={base ? `New release of ${base.event}` : 'New packet'} onClose={onClose}>
      <div className="bar">
        <label className="field grow">Event<input className="input" value={f.event} onChange={(e) => set({ event: e.target.value })} autoFocus /></label>
        <label className="field">Date<input className="input" type="date" value={f.date} onChange={(e) => set({ date: e.target.value })} /></label>
        <label className="field" style={{ width: 140 }}>Pilot<input className="input" value={f.pilot} onChange={(e) => set({ pilot: e.target.value })} /></label>
      </div>
      <div className="bar">
        <label className="field grow">Deck<select className="select" value={vid} onChange={(e) => set({ deckVersionId: e.target.value, guideId: '' })}>{ours.map((v) => <option key={v.id} value={v.id}>{v.deckName}{v.variant ? ` · ${v.variant}` : ''} v{v.number}</option>)}</select></label>
        <label className="field grow"><span><Term tip="Only frozen guides for this build can go in a packet. Freeze one on the deck's Sideboard guide tab.">Sideboard guide</Term></span><select className="select" value={f.guideId} onChange={(e) => set({ guideId: e.target.value })}><option value="">{guideOptions.length ? 'None' : 'No frozen guide for this version'}</option>{guideOptions.map((g) => <option key={g.id} value={g.id}>Frozen {fmtDate(g.updatedAt)}</option>)}</select></label>
      </div>
      <label className="field"><span><Term tip="Close-call opening hands, and whether to keep them.">Keeps</Term></span><textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={3} value={f.hardKeeps} onChange={(e) => set({ hardKeeps: e.target.value })} /></label>
      <label className="field">Risks<textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={3} value={f.risks} onChange={(e) => set({ risks: e.target.value })} /></label>
      <label className="field"><span><Term tip="The case for the choice the team didn't make.">Minority view</Term></span><textarea className="textarea" style={{ fontFamily: 'inherit', fontSize: 14 }} rows={2} value={f.minorityView} onChange={(e) => set({ minorityView: e.target.value })} /></label>
      {err && <div className="bad">{err}</div>}
      <div className="bar"><div className="grow" /><button className="btn primary" onClick={save} disabled={!f.event.trim() || !f.pilot.trim() || !vid}>Save</button></div>
    </Modal>
  );
}

function PacketView({ id }: { id: string }) {
  const { data, error } = useApi<PacketFull>(`/packets/${id}`);
  const [again, setAgain] = useState(false);
  if (error) return <div className="card bad">{error}</div>;
  if (!data) return null;
  const lists: DeckLists = data.version;
  const branches: GuideBranch[] = data.guideSnapshot ?? [];
  const lines = (s: string) => s.split('\n').filter((l) => l.trim());
  return (
    <>
      <div className="bar">
        <h1>{data.eventId ? <a href={`#/events/${data.eventId}`} style={{ color: 'inherit' }}>{data.event}</a> : data.event}{data.date ? ` · ${fmtDate(data.date)}` : ''} · {data.pilot}</h1>
        <span className="muted">Release {data.release}</span>
        {data.superseded && <span className="warn">Replaced by a newer release</span>}
        <div className="grow" />
        <button className="btn noprint" onClick={() => setAgain(true)}>New release</button>
        <button className="btn noprint" onClick={() => window.print()}>Print</button>
      </div>
      <article className="card col" style={{ gap: 24, maxWidth: 860, padding: '28px 32px' }}>
        <div>{data.deck.name} v{data.version.number} <span className="mono muted">{data.checksum}</span></div>
        {data.compiled && !data.compiled.ok && <PacketGuideProblems compiled={data.compiled} branches={branches} />}
        <div className="row" style={{ gap: 32 }}>
          {(['main', 'side'] as const).map((z) => (
            <div key={z} className="small" style={{ flex: '1 1 240px', columns: 2, columnGap: 16 }}>
              <div className="muted" style={{ columnSpan: 'all', marginBottom: 4 }}>{z === 'main' ? `Main ${data.version.mainCount}` : `Sideboard ${data.version.sideCount}`}</div>
              {lists[z].map((e) => <div key={e.name}>{e.qty} {e.name}</div>)}
            </div>
          ))}
        </div>
        {!!branches.length && (
          <section className="col" style={{ gap: 6 }}>
            <h3 style={{ fontSize: 15 }}>Sideboarding</h3>
            {branches.map((b) => {
              const t = transition(lists, null, b);
              return (
                <div key={b.id} className="bar" style={{ gap: 16, alignItems: 'baseline' }}>
                  <span className="muted" style={{ width: 180 }}>{b.opponent === 'unknown' ? 'Unknown' : b.opponent}{b.side !== 'either' ? `, ${b.side}` : ''}{b.condition ? ` (${b.condition})` : ''}</span>
                  <span className="grow">{[t.ins.map((e) => `+${e.qty} ${e.name}`).join(' '), t.outs.map((e) => `−${e.qty} ${e.name}`).join(' ')].filter(Boolean).join(' · ') || 'No changes'}{b.note ? <div className="small muted">{b.note}</div> : null}</span>
                </div>
              );
            })}
          </section>
        )}
        {([['Keeps', data.hardKeeps], ['Risks', data.risks], ['Minority view', data.minorityView]] as const).filter(([, v]) => v.trim()).map(([h, v]) => (
          <section key={h} className="col" style={{ gap: 6 }}><h3 style={{ fontSize: 15 }}>{h}</h3>{lines(v).map((l, i) => <div key={i}>{l}</div>)}</section>
        ))}
      </article>
      {again && <PacketForm base={data} onClose={() => setAgain(false)} />}
    </>
  );
}

/** A released guide is never changed, but it is checked again each time it is shown, so older releases made before a check existed are flagged. */
function PacketGuideProblems({ compiled, branches }: { compiled: GuideResult; branches: GuideBranch[] }) {
  const label = (id: string) => { const b = branches.find((x) => x.id === id); return b ? (b.opponent === 'unknown' ? 'Unknown' : b.opponent) + (b.side !== 'either' ? `, ${b.side}` : '') : ''; };
  const errors = [
    ...compiled.issues.filter((i) => i.level === 'error').map((i) => i.message),
    ...compiled.branches.flatMap((r) => r.issues.filter((i) => i.level === 'error').map((i) => `${label(r.branchId)}: ${i.message}`)),
  ];
  return <div className="col bad" style={{ gap: 4 }}>{errors.map((e, i) => <div key={i}>{e}</div>)}</div>;
}
