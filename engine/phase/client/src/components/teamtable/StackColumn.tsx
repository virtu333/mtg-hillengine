import { useCallback, useEffect, useMemo, useRef } from "react";

import type { GameObject, ObjectId, PlayerId, StackEntry, StackEntryDisplay } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { renderDescription } from "../../utils/description.ts";
import { publicName } from "../../viewmodel/cardProps.ts";
import { getWaitingForObjectChoiceIds } from "../../viewmodel/gameStateView.ts";
import { CardArt, EntryArt } from "./CardArt.tsx";
import { TableCard } from "./TableCard.tsx";
import { announcedFacts } from "./castFacts.ts";
import { choiceSummary } from "./resolving.ts";
import { stackEntrySource } from "./stackHighlights.ts";
import { usePromptClickGuard } from "./promptClick.ts";
import { useTableStore } from "./tableStore.ts";
import { RichLabel } from "../mana/RichLabel.tsx";

/** Room kept clear under the stack for the action button and its pills. */
const BOTTOM_CLEAR = 170;
const STAGE_H = 900;

interface StackColumnProps {
  top: number;
  /** The seat at the bottom of the table: whose entries are "mine". */
  near: PlayerId;
  nameOf: (player: PlayerId) => string;
}

/** Pictures of targets a one-line entry has room for. */
const ROW_TARGETS = 2;

interface EntryView {
  entry: StackEntry;
  count: number;
  isSpell: boolean;
  face: GameObject | undefined;
  detail: StackEntryDisplay | undefined;
  source: ObjectId | null;
  name: string;
  mine: boolean;
  owner: string;
  /** "being cast", "copy", "kicked", "X=3", "4 copies". */
  facts: string[];
  /** What an ability does. A spell's card says it. */
  text: string | null;
  modes: string[];
  targets: { label: string; obj: GameObject | undefined }[];
  /** Cards kept revealed with it (CR 701.20a), so they stay readable while it waits. */
  revealed: string[];
  context: string[];
  /** Set while a prompt can name this entry. */
  choose: ((event?: { detail: number }) => void) | undefined;
}

type StackDetails = Record<string, StackEntryDisplay> | undefined;

function OwnerDot({ mine }: { mine: boolean }) {
  return <i className="tt-s-dot" data-whose={mine ? "mine" : "theirs"} aria-hidden />;
}

/** Everything the hover preview adds to the card itself. */
function hoverNote(view: EntryView): string[] {
  return [
    ...(view.text ? [view.text] : []),
    ...(view.isSpell && view.facts.length ? [`Cast ${view.facts.join(", ")}.`] : []),
    ...view.modes.map((mode) => `Mode: ${mode}`),
    ...(view.targets.length ? [`Targets ${view.targets.map((t) => t.label).join(", ")}.`] : []),
    ...(view.revealed.length ? [`Revealed ${view.revealed.join(", ")}.`] : []),
    ...view.context,
  ];
}

/**
 * Hovering or focusing an entry previews its card; one that leaves under the
 * pointer takes its preview along. A source that is gone is previewed by name.
 */
function usePreview(view: EntryView) {
  const faceId = view.face?.id;
  const goneName = faceId == null ? view.detail?.source_name : undefined;
  // The same card can be previewed from elsewhere, so only a preview opened here is closed here.
  const opened = useRef(false);
  const close = useCallback(() => {
    if (!opened.current) return;
    opened.current = false;
    const { unpeek, unpeekCard } = useTableStore.getState();
    if (faceId != null) unpeek(faceId);
    else if (goneName) unpeekCard(goneName);
  }, [faceId, goneName]);
  useEffect(() => close, [close]);
  if (faceId == null && !goneName) return { hover: {}, focus: {} };
  const open = () => {
    opened.current = true;
    const { peek, peekCard } = useTableStore.getState();
    if (faceId != null) peek(faceId, hoverNote(view));
    else if (goneName) peekCard(goneName, hoverNote(view));
  };
  return {
    hover: {
      onMouseEnter: open,
      onMouseLeave: close,
      // Right-click opens the card's full text, as it does on every other card.
      onContextMenu: (event: React.MouseEvent) => {
        event.preventDefault();
        if (faceId != null) useTableStore.getState().openDetail(faceId);
      },
    },
    focus: { onFocus: open, onBlur: close },
  };
}

/** The entry's name, as buttons are labelled: "Target X" while a prompt can name it. */
function entryLabel(view: EntryView): string {
  return view.choose && !view.isSpell ? `Target ${view.name}` : view.name;
}

/** What resolves next, or is resolving now: a whole card for a spell, the art for an ability, and its words. */
function BigEntry({ view, resolving }: { view: EntryView; resolving?: string }) {
  const preview = usePreview(view);
  const { entry, face, isSpell, choose, count, modes, targets, revealed } = view;
  const showsCard = isSpell && face != null;
  const facts = [view.owner, ...(resolving != null ? [resolving] : view.facts)].join(" · ");
  const targetLabels = targets.map((t) => t.label).filter(Boolean).join(", ");
  return (
    // The words belong to the ability's picture. A spell's card previews itself.
    <div className={resolving != null ? "tt-sbig tt-resolving" : "tt-sbig"} {...(showsCard ? {} : preview.hover)}>
      {showsCard ? (
        <TableCard
          obj={face}
          size="lg"
          faceSize="normal"
          bare
          count={count}
          marks={choose ? ["tgt"] : undefined}
          note={hoverNote(view)}
          onClick={choose && ((_id, event) => choose(event))}
        />
      ) : (
        // An ability's source is still on the board: only its art is drawn, so
        // the permanent keeps the one element that carries its object id.
        <button
          type="button"
          className={choose ? "tt-sart tt-tgt" : "tt-sart"}
          data-motion-key={`ability:${entry.id}`}
          data-motion-from={view.source ?? undefined}
          aria-label={entryLabel(view)}
          onClick={choose}
          {...preview.focus}
        >
          <EntryArt obj={face} detail={view.detail} />
        </button>
      )}
      <div className="tt-swords">
        {!showsCard && (
          <span className="tt-sname"><OwnerDot mine={view.mine} />{view.name}{count > 1 ? ` ×${count}` : ""}</span>
        )}
        <span className="tt-sfacts">{showsCard && <OwnerDot mine={view.mine} />}<RichLabel text={facts} size="xs" /></span>
        {view.text && <RichLabel text={view.text} size="xs" className="tt-stext" />}
        {modes.map((mode, i) => (
          // CR 700.2d: the same mode can be chosen more than once.
          <RichLabel key={i} text={mode} size="xs" className="tt-smode" />
        ))}
        {revealed.length > 0 && <span className="tt-sfacts">Revealed {revealed.join(", ")}</span>}
        {targets.length > 0 && (
          <span className="tt-sto">
            {targets.slice(0, ROW_TARGETS).map((t, i) => t.obj && <CardArt key={i} obj={t.obj} className="tt-starget" />)}
            <span><span className="sr-only">targets </span>{targetLabels}</span>
          </span>
        )}
      </div>
    </div>
  );
}

/** What waits underneath: one line, with its target at the end. The whole line is the button. */
function RowEntry({ view }: { view: EntryView }) {
  const preview = usePreview(view);
  const { entry, face, isSpell, choose, count, targets } = view;
  const types = isSpell ? (face?.card_types.core_types ?? []).join(" ") : null;
  const line = [
    ...view.facts,
    ...view.modes,
    ...(view.text ? [view.text] : []),
    ...(view.revealed.length ? [`revealed ${view.revealed.join(", ")}`] : []),
  ].join(" · ") || types;
  // The picture is what the motion layer follows. An ability's source keeps
  // the object id on the board, so its picture has a key of its own.
  const motion = isSpell
    ? { "data-object-id": entry.id }
    : { "data-motion-key": `ability:${entry.id}`, "data-motion-from": view.source ?? undefined };
  return (
    <button
      type="button"
      className={["tt-srow", isSpell ? "tt-srow-spell" : "", choose ? "tt-tgt" : ""].filter(Boolean).join(" ")}
      aria-label={entryLabel(view)}
      aria-description={[view.owner, line, targets.length ? `targets ${targets.map((t) => t.label).join(", ")}` : ""].filter(Boolean).join(" · ")}
      onClick={choose}
      {...preview.hover}
      {...preview.focus}
    >
      <span className="tt-sthumb" {...motion}><EntryArt obj={face} detail={view.detail} /></span>
      <span className="tt-sline">
        <span className="tt-sname"><OwnerDot mine={view.mine} />{view.name}{count > 1 ? ` ×${count}` : ""}</span>
        {line && <RichLabel text={line} size="xs" className="tt-stext" />}
      </span>
      {targets.length > 0 && (
        <span className="tt-sto">
          {targets.slice(0, ROW_TARGETS).map((t, i) => (t.obj
            ? <CardArt key={i} obj={t.obj} className="tt-starget" />
            : <span key={i}>{t.label}</span>))}
          {targets.length > ROW_TARGETS && <span>+{targets.length - ROW_TARGETS}</span>}
        </span>
      )}
    </button>
  );
}

/**
 * The stack, top first, down the right edge. What resolves next is big;
 * everything under it is one line. A gold dot is yours, a blue one theirs.
 * Hovering an entry rings its source and targets on the board. Grouping of
 * identical triggers is the engine's. When a prompt can name a stack object
 * (a counterspell, Tidebinder, a retarget), legal entries get the gold ring
 * and a click chooses them.
 */
export function StackColumn({ top, near, nameOf }: StackColumnProps) {
  const stack = useGameStore((s) => s.gameState?.stack);
  const objects = useGameStore((s) => s.gameState?.objects);
  const groups = useGameStore((s) => s.gameState?.derived?.stack_display_groups);
  const details: StackDetails = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  const revealedByEntry = useGameStore((s) => s.gameState?.derived?.stack_revealed_cards);
  const setStackFocus = useTableStore((s) => s.setStackFocus);
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  const fresh = usePromptClickGuard();
  const choices = useMemo(
    () => new Set<ObjectId>(canAct ? getWaitingForObjectChoiceIds(waitingFor) : []),
    [canAct, waitingFor],
  );

  // CR 608.2: a spell or ability that is resolving has left the stack but is
  // still in front of both players until its choices are made.
  const resolving = useGameStore((s) => s.gameState?.resolving_stack_entry);
  const resolvingEntry = resolving
    && waitingFor
    && waitingFor.type !== "Priority"
    && !(stack ?? []).some((entry) => entry.id === resolving.id)
    ? resolving
    : null;

  const rows = useMemo(() => {
    if (!stack || stack.length === 0) return [];
    const byId = new Map(stack.map((e) => [e.id, e]));
    const ordered: { entry: StackEntry; count: number; members: ObjectId[] }[] = groups && groups.length
      ? groups
          .map((g) => ({ entry: byId.get(g.representative)!, count: g.count, members: g.member_ids }))
          .filter((r) => r.entry)
      : stack.map((entry) => ({ entry, count: 1, members: [entry.id] }));
    // Both lists run bottom to top; show the top first.
    return [...ordered].reverse();
  }, [stack, groups]);

  const viewOf = (entry: StackEntry, count: number, members: readonly ObjectId[]): EntryView => {
    const detail = details?.[String(entry.id)];
    const source = stackEntrySource(entry);
    const face = objects?.[entry.id] ?? (source != null ? objects?.[source] : undefined);
    const isSpell = entry.kind.type === "Spell";
    // CR 112.2: whoever controls it now, which can be someone other than its caster.
    const controller = detail?.controller ?? entry.controller;
    const name = isSpell && face ? publicName(face) : detail?.source_name ?? (face ? publicName(face) : "Ability");
    // A grouped entry answers for its first legal member, as Phase's stack does.
    const choiceId = members.find((id) => choices.has(id)) ?? (choices.has(entry.id) ? entry.id : null);
    const copies = detail?.provenance?.type === "Storm" ? [`${detail.provenance.data.copy_count} copies`] : [];
    return {
      entry,
      count,
      isSpell,
      face,
      detail,
      source,
      name,
      mine: controller === near,
      owner: nameOf(controller),
      // CR 601.2b-f: what was announced with the spell (X, kicker, evoke,
      // warp, bargain, gift, replicate), and whether it is still being cast.
      facts: [
        ...(detail?.is_pending ? ["being cast"] : []),
        ...(isSpell && objects?.[entry.id]?.is_copy ? ["copy"] : []),
        ...(isSpell ? announcedFacts(detail) : []),
        ...copies,
      ],
      text: isSpell
        ? null
        : detail?.ability_description
          ? renderDescription(detail.ability_description, name)
          : detail?.kind_label ?? "Ability",
      modes: isSpell ? (detail?.selected_mode_labels ?? []) : [],
      targets: (detail?.targets ?? [])
        .filter((t) => t.label)
        // Players go by the names the rest of the table uses: against the bot, the server knows only seat numbers.
        .map((t) => ("Object" in t.target
          ? { label: t.label, obj: objects?.[t.target.Object] }
          : { label: nameOf(t.target.Player), obj: undefined })),
      revealed: revealedByEntry?.[String(entry.id)] ?? [],
      context: (detail?.trigger_context ?? []).map((c) => c.label).filter(Boolean),
      choose: choiceId == null
        ? undefined
        : (event) => {
          if (fresh(event ?? { detail: 0 })) void dispatchAction({ type: "ChooseTarget", data: { target: { Object: choiceId } } });
        },
    };
  };

  const resolvingView = resolvingEntry ? viewOf(resolvingEntry, 1, []) : null;
  const showResolving = resolvingView?.face != null;
  if (rows.length === 0 && !showResolving) return null;

  // The player making the choice has the prompt; the line is for the seat that waits.
  const summary = canAct ? null : choiceSummary(waitingFor);

  return (
    <div className="tt-stack" style={{ top, maxHeight: STAGE_H - top - BOTTOM_CLEAR }} aria-label="Stack">
      {resolvingView && showResolving && (
        <div className="tt-sitem">
          <BigEntry view={resolvingView} resolving={["resolving", ...(summary ? [summary] : [])].join(" · ")} />
        </div>
      )}
      {rows.map(({ entry, count, members }, index) => {
        const view = viewOf(entry, count, members);
        return (
          <div key={entry.id} className="tt-sitem" onMouseEnter={() => setStackFocus(entry.id)} onMouseLeave={() => setStackFocus(null)}>
            {index === 0 && !showResolving ? <BigEntry view={view} /> : <RowEntry view={view} />}
          </div>
        );
      })}
    </div>
  );
}
