import { useLayoutEffect, useMemo } from "react";
import type { GameObject, ObjectId, PlayerId, StackEntry } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { renderDescription } from "../../../utils/description.ts";
import { usePerspectivePlayerId } from "../../../hooks/usePlayerId.ts";
import { useReadStore } from "../read/readStore.ts";
import { RichLabel } from "../../mana/RichLabel.tsx";
import { CardFace } from "../CardFace.tsx";
import { LOOK } from "../look.ts";
import { TableCard } from "../TableCard.tsx";
import { announcedFacts } from "../castFacts.ts";
import { stackEntrySource } from "../stackHighlights.ts";
import { useTableStore } from "../tableStore.ts";

export const BACK_TOP = 44;
export const FRONT_TOP = 139;
export const FRONT_BOTTOM = 563;
export const LAND_TOP = 574;
const MID = 351;

/** Steps attackers into the middle and puts each blocker against the creature it blocks. */
export function Lanes() {
  const gameState = useGameStore((s) => s.gameState);
  const waitingFor = useGameStore((s) => s.waitingFor);
  const picked = useUiStore((s) => s.selectedAttackers);
  const assigned = useUiStore((s) => s.blockerAssignments);
  const readOpen = useReadStore((s) => s.open);
  const me = usePerspectivePlayerId();
  useLayoutEffect(() => {
    const stage = document.querySelector<HTMLElement>(".tt-stage");
    if (!stage || !gameState) return;
    const find = (id: ObjectId): HTMLElement | null => {
      const el = stage.querySelector<HTMLElement>(`.tt-row [data-object-id="${id}"]`);
      return el?.closest<HTMLElement>(".tt-host") ?? el;
    };
    const attackers = new Set<ObjectId>();
    const blocks = new Map<ObjectId, ObjectId[]>();
    const combat = gameState.combat;
    if (waitingFor?.type === "DeclareAttackers") picked.forEach((id) => attackers.add(id));
    else combat?.attackers.forEach((a) => attackers.add(a.object_id));
    const pair = (b: ObjectId, a: ObjectId) => blocks.set(a, [...(blocks.get(a) ?? []), b]);
    if (waitingFor?.type === "DeclareBlockers") assigned.forEach((as, b) => [...as].slice(0, 1).forEach((a) => pair(b, a)));
    else Object.entries(combat?.blocker_to_attacker ?? {}).forEach(([b, as]) => { if (as[0] != null) pair(Number(b), as[0]); });
    const on = new Set<HTMLElement>();
    stage.querySelectorAll(".tt-under").forEach((e) => e.classList.remove("tt-under"));
    const place = (el: HTMLElement, x: number, y: number, z: number) => {
      el.classList.add("tt-lane");
      el.style.setProperty("--lx", `${x}px`);
      el.style.setProperty("--ly", `${y}px`);
      el.style.setProperty("--lz", String(z));
      on.add(el);
    };
    const boxOf = (el: HTMLElement) => {
      const row = el.closest<HTMLElement>(".tt-row")!;
      const tile = el.classList.contains("tt-host") ? el.lastElementChild as HTMLElement : el;
      return { x: row.offsetLeft + el.offsetLeft, y: row.offsetTop + el.offsetTop, w: tile.offsetWidth, h: tile.offsetHeight };
    };
    // A gang of blockers stands side by side when the attackers beside it leave the room.
    const spots = [...attackers].flatMap((id) => {
      const el = find(id); const n = blocks.get(id)?.length ?? 0;
      if (!el || n === 0) return [];
      const a = boxOf(el); const b = find(blocks.get(id)![0]); const w = b ? boxOf(b).w + 6 : a.w;
      return [{ id, w, x0: a.x + a.w / 2 - (n * w) / 2, x1: a.x + a.w / 2 + (n * w) / 2 }];
    });
    const stepFor = (id: ObjectId, w: number) => {
      const me2 = spots.find((q) => q.id === id);
      return me2 && spots.every((q) => q.id === id || q.x1 <= me2.x0 || q.x0 >= me2.x1) ? me2.w : Math.min(w * 0.62, 90);
    };
    for (const id of attackers) {
      const el = find(id);
      if (!el) continue;
      const near = gameState.objects[id]?.controller === me;
      const a = boxOf(el);
      const defs = (blocks.get(id) ?? []).map(find).filter((e): e is HTMLElement => e != null);
      const other = near ? ".tt-row[data-front=far]" : ".tt-row[data-front=near]";
      const hb = defs.length ? boxOf(defs[0]).h : stage.querySelector<HTMLElement>(`${other} .tt-card`)?.offsetHeight ?? a.h;
      // The line the two meet on: the middle, unless a blocker there would cover its own row's names.
      const line = near ? Math.max(MID, FRONT_TOP + 2 * hb + 8) : Math.min(MID, FRONT_BOTTOM - 2 * hb - 8);
      if (LOOK.has("full")) {
        // Whole cards: the attacker steps forward and the two overlap, each showing its name and art.
        const y = near ? Math.min(a.y - 40, 352) : Math.max(a.y + 40, 351 - a.h + 0);
        const top = near ? y : y;
        place(el, 0, top - a.y, near ? 15 : 12);
        (near ? defs : defs.length ? [el] : []).forEach((e) => e.classList.add("tt-under"));
        const st = defs.length > 1 ? stepFor(id, a.w) : 0;
        defs.forEach((d, i) => {
          const b = boxOf(d);
          const cx = a.x + a.w / 2 + (i - (defs.length - 1) / 2) * st;
          place(d, cx - b.w / 2 - b.x, (near ? top - b.h * 0.6 : top + a.h * 0.6) - b.y, near ? 13 : 14 + defs.length - i);
        });
        continue;
      }
      place(el, 0, near ? line + 3 - a.y : line - 3 - a.h - a.y, 12);
      const step = defs.length > 1 ? stepFor(id, a.w) : 0;
      defs.forEach((d, i) => {
        const b = boxOf(d);
        const cx = a.x + a.w / 2 + (i - (defs.length - 1) / 2) * step;
        place(d, cx - b.w / 2 - b.x, near ? line - 3 - b.h - b.y : line + 3 - b.y, 13 + defs.length - i);
      });
    }
    stage.querySelectorAll<HTMLElement>(".tt-lane").forEach((el) => { if (!on.has(el)) el.classList.remove("tt-lane", "tt-under"); });
    stage.classList.toggle("tt-fighting", on.size > 0);
  });
  void readOpen;
  return null;
}

export function Thumb({ obj, className = "", w }: { obj: GameObject; className?: string; w?: number }) {
  return <span className={`tt-thumb ${className}`} style={w ? { width: w } : undefined}><CardFace obj={obj} size="normal" /></span>;
}

const BOTTOM_CLEAR = 170;
/** The stack as a list: what resolves next is big, what waits under it is one line each. */
export function StackList({ top, rows, nameOf, choices, choose }: {
  top: number;
  rows: { entry: StackEntry; count: number; members: ObjectId[] }[];
  nameOf: (p: PlayerId) => string;
  choices: ReadonlySet<ObjectId>;
  choose: (id: ObjectId, event?: { detail: number }) => void;
}) {
  const objects = useGameStore((s) => s.gameState?.objects);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  const me = usePerspectivePlayerId();
  const setStackFocus = useTableStore((s) => s.setStackFocus);
  const peek = useTableStore((s) => s.peek);
  const unpeek = useTableStore((s) => s.unpeek);
  return (
    <div className="tt-stk2" style={{ top, maxHeight: 900 - top - BOTTOM_CLEAR }} aria-label="Stack">
      {rows.map(({ entry, count, members }, index) => {
        const detail = details?.[String(entry.id)];
        const source = stackEntrySource(entry);
        const face = objects?.[entry.id] ?? (source != null ? objects?.[source] : undefined);
        const isSpell = entry.kind.type === "Spell";
        const mine = entry.controller === me;
        const text = detail?.ability_description
          ? renderDescription(detail.ability_description, detail.source_name ?? face?.name ?? "it")
          : detail?.kind_label ?? "";
        const facts = isSpell ? announcedFacts(detail) : [];
        const targets = (detail?.targets ?? []).map((t, i) => ({
          key: i, label: t.label, obj: "Object" in t.target ? objects?.[t.target.Object] : undefined,
        }));
        const choice = members.find((id) => choices.has(id)) ?? (choices.has(entry.id) ? entry.id : null);
        const props = {
          onMouseEnter: () => { setStackFocus(entry.id); if (face && !(isSpell && index === 0)) peek(face.id, isSpell ? [] : [text]); },
          onMouseLeave: () => { setStackFocus(null); if (face) unpeek(face.id); },
          onClick: choice == null ? undefined : (e: React.MouseEvent) => choose(choice, e),
        };
        const name = `${detail?.source_name ?? face?.name ?? "Ability"}${count > 1 ? ` ×${count}` : ""}`;
        const Targets = targets.length > 0 && (
          <span className="tt-s2-t">
            {targets.map((t) => t.obj ? <Thumb key={t.key} obj={t.obj} className="tt-s2-tt" /> : <b key={t.key}>{t.label}</b>)}
          </span>
        );
        const cls = `${mine ? "mine" : "theirs"}${choice != null ? " tt-s2-pick" : ""}`;
        if (index === 0) {
          return (
            <div key={entry.id} className={`tt-s2-top ${cls}`} {...props}>
              {isSpell && face
                ? <TableCard obj={face} size="lg" faceSize="normal" bare count={count} marks={choice != null ? ["tgt"] : undefined} onClick={(_, e) => choice != null && choose(choice, e)} />
                : face && <span className="tt-s2-art" data-motion-key={`ability:${entry.id}`} data-motion-from={source ?? undefined}><Thumb obj={face} /></span>}
              <div className="tt-s2-txt">
                <span className="tt-s2-n"><i />{name}</span>
                {!isSpell && <RichLabel text={text} size="xs" className="tt-s2-d" />}
                {facts.length > 0 && <span className="tt-s2-d">{facts.join(", ")}</span>}
                {targets.length > 0 && <span className="tt-s2-to">{Targets}{targets.map((t) => t.label).filter(Boolean).join(", ")}</span>}
              </div>
              <span className="tt-sr">{nameOf(entry.controller)}</span>
            </div>
          );
        }
        return (
          <div key={entry.id} className={`tt-s2-row ${cls}${isSpell ? " spell" : ""}`} {...props}
            data-object-id={isSpell ? entry.id : undefined} data-motion-key={isSpell ? undefined : `ability:${entry.id}`}>
            {face && <Thumb obj={face} className="tt-s2-img" />}
            <div className="tt-s2-txt">
              <span className="tt-s2-n"><i />{name}</span>
              <RichLabel text={isSpell ? (facts.join(", ") || (face?.card_types.core_types.join(" ") ?? "")) : text} size="xs" className="tt-s2-d" />
            </div>
            {Targets}
          </div>
        );
      })}
    </div>
  );
}

/** The art of each spell or ability on the stack, as a round badge on whatever it points at. */
export function useTargetArt(): Map<ObjectId, GameObject[]> {
  const stack = useGameStore((s) => s.gameState?.stack);
  const objects = useGameStore((s) => s.gameState?.objects);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  return useMemo(() => {
    const out = new Map<ObjectId, GameObject[]>();
    for (const entry of stack ?? []) {
      const src = stackEntrySource(entry);
      const face = objects?.[entry.id] ?? (src != null ? objects?.[src] : undefined);
      if (!face) continue;
      for (const t of details?.[String(entry.id)]?.targets ?? []) {
        if ("Object" in t.target) out.set(t.target.Object, [...(out.get(t.target.Object) ?? []), face]);
      }
    }
    return out;
  }, [stack, objects, details]);
}
