import type { GameEvent, GameState, ObjectId, PlayerId } from "../../../adapter/types.ts";
import { movedCount, planMotion, type MotionPlan, type Place } from "./plan.ts";
import {
  EASE_OUT,
  FADE_MS,
  HIT_MS,
  INTENT_TIMEOUT_MS,
  LIFE_FADE_MS,
  LIFE_HOLD_MS,
  MAX_ANIMATED,
  PULSE_MS,
  REDUCED_FADE_MS,
  REFLOW_MS,
  SOURCE_MS,
  moveDuration,
  staggerDelay,
  withinGroup,
  type MotionLevel,
} from "./timing.ts";

/**
 * Motion for the team table. The board always commits first; this only shows
 * how it got there (FLIP: measure where things were, let React draw where
 * they are, then animate from the old place to the new one).
 *
 * - Nothing waits on it: no input lock, no queue, no delay before a pass. The
 *   layer it draws in has pointer-events: none, and cards keep their final
 *   places in the layout while they glide, so clicks and the engine never see
 *   an animation.
 * - It reads the DOM through a small contract the table follows:
 *     data-object-id          one element per card on the table
 *     data-motion-members     every card a grouped pile stands for
 *     data-motion-key         other moving things (ability strips, card backs)
 *     data-motion-from        where a new element comes from (an ability's source)
 *     data-motion-anchor      piles, hands and life totals ("graveyard:0", "life:1")
 * - Position moves animate the individual `translate` property with
 *   composite "add", so they sit on top of the table's own translate offsets
 *   (attacking and blocking cards) and its rotate-for-tapped transitions.
 */

/** A box in stage units (the table's own 1440×900 design space). */
interface Box {
  cx: number;
  cy: number;
  w: number;
  h: number;
}

interface Captured {
  el: HTMLElement;
  /** Where it was drawn, transforms included. */
  box: Box;
  /** Its layout size before transforms (what a clone must be given). */
  layoutW: number;
  layoutH: number;
}

interface Frame {
  /** Elements by key: "o:<object id>" or "k:<motion key>". */
  els: Map<string, Captured>;
  /** Which element shows each object id (a pile shows several). */
  owners: Map<ObjectId, string>;
  anchors: Map<string, Captured>;
}

type ArrivalFrom = { box: Box; fromAnchor: boolean; anchor?: string };

const MOTION_ATTRS = ["data-object-id", "data-motion-members", "data-motion-key", "data-motion-from", "data-motion-anchor", "id"];
const LAST_SEEN_MS = 10_000;

function center(rect: DOMRect, origin: DOMRect, scale: number): Box {
  return {
    cx: (rect.left + rect.width / 2 - origin.left) / scale,
    cy: (rect.top + rect.height / 2 - origin.top) / scale,
    w: rect.width / scale,
    h: rect.height / scale,
  };
}

function distance(a: Box, b: Box): number {
  return Math.hypot(a.cx - b.cx, a.cy - b.cy);
}

function longEdge(box: Box): number {
  return Math.max(box.w, box.h);
}

function isVisibleBox(box: Box): boolean {
  return box.w > 1 && box.h > 1;
}

export class MotionDirector {
  private stage: HTMLElement | null = null;
  private layer: HTMLElement | null = null;
  private pending: { frame: Frame; prev: GameState | null; events: GameEvent[] } | null = null;
  private running = new Set<Animation>();
  private ghosts = new Set<HTMLElement>();
  private lastSeen = new Map<ObjectId, { box: Box; at: number }>();
  private lifeChips = new Map<PlayerId, { el: HTMLElement; total: number; timer: number }>();
  private intents = new Map<ObjectId, { el: Element; cls: string; kind: "play" | "tap"; timer: number }>();

  attach(stage: HTMLElement, layer: HTMLElement): void {
    this.stage = stage;
    this.layer = layer;
  }

  detach(): void {
    this.clearAll();
    this.stage = null;
    this.layer = null;
  }

  /**
   * The store just committed a new board and React hasn't drawn it yet:
   * remember where everything is on screen now.
   */
  before(prev: GameState | null, next: GameState | null, events: readonly GameEvent[], level: MotionLevel): void {
    if (!this.stage) return;
    this.settleIntents(next);
    // Off: nothing to measure; after() clears whatever is still on screen.
    if (level === "off") return;
    if (this.pending) {
      // Two commits before one render: keep the first picture, collect events.
      this.pending.events.push(...events);
    } else {
      this.pending = { frame: this.capture(), prev, events: [...events] };
    }
  }

  /** React has drawn the new board (layout effect): animate from the old places. */
  after(next: GameState | null, viewer: PlayerId, level: MotionLevel): void {
    const pending = this.pending;
    this.pending = null;
    if (!this.stage || !this.layer) return;
    if (!pending || !next || level === "off" || (typeof document !== "undefined" && document.hidden)) {
      if (level === "off") this.clearAll();
      this.remember(pending?.frame ?? null, null);
      return;
    }
    const plan = planMotion({ prev: pending.prev, next, events: pending.events, viewer });
    if (!plan.animate || movedCount(plan) > MAX_ANIMATED) {
      this.clearAll();
      this.remember(null, this.capture());
      return;
    }
    // Write (cancel the moves still running), then read the new layout, then write.
    this.cancelMoves();
    const now = this.capture();
    this.play(pending.frame, now, plan, level, next, viewer);
    this.remember(pending.frame, now);
  }

  /**
   * Your own click, shown at once while the engine answers: a hand card lifts
   * as it's sent, a land turns as it's tapped. Dropped when the board shows
   * the result, or after a short wait if the engine refuses.
   */
  intent(kind: "play" | "tap", id: ObjectId): void {
    if (!this.stage) return;
    const el = this.stage.querySelector(`[data-object-id="${id}"]`)
      ?? this.stage.querySelector(`[data-motion-members~="${id}"]`);
    if (!el) return;
    this.dropIntent(id);
    const cls = kind === "play" ? "tt-m-sent" : "tt-m-tap";
    // A pile of identical lands turning as one would be wrong; only single cards turn.
    if (kind === "tap" && (el.getAttribute("data-object-id") !== String(id) || el.hasAttribute("data-motion-members"))) return;
    el.classList.add(cls);
    const timer = window.setTimeout(() => this.dropIntent(id), INTENT_TIMEOUT_MS);
    this.intents.set(id, { el, cls, kind, timer });
  }

  // ── Reading the table ────────────────────────────────────────────────

  private scale(): { origin: DOMRect; scale: number } {
    const stage = this.stage!;
    const origin = stage.getBoundingClientRect();
    const scale = stage.offsetWidth > 0 ? origin.width / stage.offsetWidth : 1;
    return { origin, scale: scale > 0 ? scale : 1 };
  }

  private capture(): Frame {
    const frame: Frame = { els: new Map(), owners: new Map(), anchors: new Map() };
    const stage = this.stage;
    if (!stage) return frame;
    const { origin, scale } = this.scale();
    const read = (el: HTMLElement): Captured => ({
      el,
      box: center(el.getBoundingClientRect(), origin, scale),
      layoutW: el.offsetWidth,
      layoutH: el.offsetHeight,
    });
    const nodes = stage.querySelectorAll<HTMLElement>("[data-object-id],[data-motion-key],[data-motion-anchor]");
    for (const el of nodes) {
      if (this.layer?.contains(el)) continue;
      const anchor = el.getAttribute("data-motion-anchor");
      if (anchor && !frame.anchors.has(anchor)) frame.anchors.set(anchor, read(el));
      const objectId = el.getAttribute("data-object-id");
      const key = objectId != null ? `o:${objectId}` : el.hasAttribute("data-motion-key") ? `k:${el.getAttribute("data-motion-key")}` : null;
      if (!key || frame.els.has(key)) continue;
      const captured = read(el);
      if (!isVisibleBox(captured.box)) continue;
      frame.els.set(key, captured);
      if (objectId != null) {
        const id = Number(objectId) as ObjectId;
        frame.owners.set(id, key);
        const members = el.getAttribute("data-motion-members");
        if (members) {
          for (const m of members.split(/\s+/)) {
            const memberId = Number(m) as ObjectId;
            if (m && !frame.owners.has(memberId)) frame.owners.set(memberId, key);
          }
        }
      }
    }
    return frame;
  }

  private remember(before: Frame | null, now: Frame | null): void {
    const at = Date.now();
    if (before) {
      for (const [id, key] of before.owners) {
        if (!now?.owners.has(id)) {
          const c = before.els.get(key);
          if (c) this.lastSeen.set(id, { box: c.box, at });
        }
      }
    }
    if (now) {
      for (const [id, key] of now.owners) {
        const c = now.els.get(key);
        if (c) this.lastSeen.set(id, { box: c.box, at });
      }
    }
    for (const [id, seen] of this.lastSeen) if (at - seen.at > LAST_SEEN_MS) this.lastSeen.delete(id);
  }

  // ── Playing one update ───────────────────────────────────────────────

  private play(before: Frame, now: Frame, plan: MotionPlan, level: MotionLevel, next: GameState, viewer: PlayerId): void {
    const full = level === "full";
    const arrivals: { c: Captured; from: ArrivalFrom }[] = [];
    const ghostsById = new Map<ObjectId, HTMLElement>();

    for (const [key, c] of now.els) {
      const prior = before.els.get(key);
      if (prior) {
        const d = distance(prior.box, c.box);
        if (d < 1 && Math.abs(longEdge(prior.box) / longEdge(c.box) - 1) < 0.03) continue;
        if (full) this.move(c, prior.box, d < 150 ? REFLOW_MS : moveDuration(d), 0, false);
        else if (d >= 150) this.fadeIn(c.el, 0);
        continue;
      }
      const from = this.arrivalFrom(key, c, before, now, plan, next, viewer);
      if (from) arrivals.push({ c, from });
    }

    // Cards from the same pile or hand in one update leave one after another.
    const groups = new Map<string, { c: Captured; from: ArrivalFrom }[]>();
    for (const a of arrivals) {
      const groupKey = a.from.anchor ?? `@${a.c.box.cx}:${a.c.box.cy}`;
      const list = groups.get(groupKey) ?? [];
      list.push(a);
      groups.set(groupKey, list);
    }
    for (const list of groups.values()) {
      list.sort((a, b) => a.c.box.cx - b.c.box.cx);
      list.forEach(({ c, from }, i) => {
        const delay = staggerDelay(i, list.length);
        if (!full) {
          this.fadeIn(c.el, delay);
          return;
        }
        if (!isVisibleBox(from.box)) {
          this.appear(c.el, delay);
          return;
        }
        this.move(c, from.box, withinGroup(moveDuration(distance(from.box, c.box)), delay), delay, from.fromAnchor);
      });
    }

    // Cards that joined a pile with no element of their own before (a land
    // from the opponent's hand onto a pile of the same land): a copy of the
    // pile's card flies in from where the card came from.
    if (full) {
      for (const [id, nowKey] of now.owners) {
        if (nowKey === `o:${id}` || before.owners.has(id) || !before.els.has(nowKey)) continue;
        const origin = plan.origins.get(id);
        if (!origin || origin.kind === "none" || origin.kind === "fade") continue;
        const from = this.placeBox(origin, before, now);
        const pile = now.els.get(nowKey);
        if (from && pile) this.flyFrom(from, pile);
      }
    }

    // Departures: cards whose element is gone, or that merged into a pile.
    const departed = new Map<string, { c: Captured; to: Box | null; intoHand: boolean; ids: ObjectId[] }>();
    for (const [id, key] of before.owners) {
      const nowKey = now.owners.get(id);
      if (nowKey === key) continue;
      const c = before.els.get(key);
      if (!c) continue;
      let to: Box | null | undefined;
      let intoHand = false;
      if (nowKey) {
        // Still on the table: its own element (an arrival, above) or a pile it joined.
        if (nowKey === `o:${id}`) continue;
        to = now.els.get(nowKey)?.box;
      } else {
        const place = plan.destinations.get(id);
        intoHand = place?.kind === "anchor" && place.anchor.startsWith("hand:");
        to = this.placeBox(place, now, before);
      }
      if (to === undefined) continue;
      const groupKey = `${key}>${to ? `${Math.round(to.cx)}:${Math.round(to.cy)}` : "fade"}`;
      const entry = departed.get(groupKey) ?? { c, to, intoHand, ids: [] };
      entry.ids.push(id);
      departed.set(groupKey, entry);
    }
    for (const { c, to, intoHand, ids } of departed.values()) {
      const ghost = this.ghostOf(c);
      if (!ghost) continue;
      for (const id of ids) ghostsById.set(id, ghost);
      if (!full || !to) this.fadeOutGhost(ghost, full);
      else this.flyGhost(ghost, c.box, to, intoHand);
    }
    // Ability strips that resolved, and other keyed things that left.
    for (const [key, c] of before.els) {
      if (!key.startsWith("k:ability:") || now.els.has(key)) continue;
      const ghost = this.ghostOf(c);
      if (ghost) this.fadeOutGhost(ghost, full);
    }

    if (full) {
      for (const flight of plan.pileFlights) {
        // A card drawn on its own (one you looked at while surveilling) moved as itself above.
        // A flight with no ids was read from the piles' sizes: nothing on screen made it.
        if (flight.ids.length > 0 && flight.ids.every((id) => before.owners.has(id) || now.owners.has(id))) continue;
        const from = now.anchors.get(flight.from) ?? before.anchors.get(flight.from);
        const to = now.anchors.get(flight.to) ?? before.anchors.get(flight.to);
        if (from && to) this.flyFrom(from.box, to);
      }
    }

    // Marks: they don't move, so reduced motion keeps them.
    for (const id of plan.hits) {
      const key = now.owners.get(id);
      const el = key ? now.els.get(key)?.el : ghostsById.get(id);
      if (el) this.outline(el, "rgba(200, 68, 47, 0.95)", "rgba(200, 68, 47, 0)", HIT_MS);
    }
    for (const id of plan.sources) {
      const key = now.owners.get(id);
      const el = key ? now.els.get(key)?.el : undefined;
      if (el) this.outline(el, "rgba(242, 193, 78, 1)", "rgba(242, 193, 78, 0)", SOURCE_MS);
    }
    if (full) {
      for (const id of plan.pulses) {
        const key = now.owners.get(id);
        const el = key ? now.els.get(key)?.el : undefined;
        if (!el) continue;
        for (const badge of el.querySelectorAll<HTMLElement>(":scope > .tt-pt, :scope > .tt-ctr, :scope > .tt-coins")) this.pulse(badge, 1.3);
      }
    }
    for (const [player, delta] of plan.life) this.lifeChange(player, delta, now, full);
  }

  /** Where a card with no element before this update comes from. */
  private arrivalFrom(key: string, c: Captured, before: Frame, now: Frame, plan: MotionPlan, next: GameState, viewer: PlayerId): ArrivalFrom | null {
    const appear: ArrivalFrom = { box: { cx: c.box.cx, cy: c.box.cy, w: 0, h: 0 }, fromAnchor: true };
    if (key.startsWith("o:")) {
      const id = Number(key.slice(2)) as ObjectId;
      // Shown before by another element (it split off a pile).
      const shownBy = before.owners.get(id);
      const shown = shownBy ? before.els.get(shownBy) : undefined;
      if (shown) return { box: shown.box, fromAnchor: false };
      const origin = plan.origins.get(id);
      const seen = this.lastSeen.get(id);
      // Out of view for a moment and back (a spell set aside while you chose
      // its targets): continue from where it was last drawn.
      if (!origin || origin.kind === "none") return seen ? { box: seen.box, fromAnchor: false } : null;
      if (origin.kind === "anchor" && origin.anchor === `hand:${viewer}` && seen) return { box: seen.box, fromAnchor: false };
      if (origin.kind === "fade") return appear;
      const box = this.placeBox(origin, before, now);
      if (!box) return appear;
      return { box, fromAnchor: origin.kind === "anchor", anchor: origin.kind === "anchor" ? origin.anchor : undefined };
    }
    if (key.startsWith("k:back:")) {
      // "back:<player>:<index>": the newest backs of a hand that drew come from the library.
      const [, , player, index] = key.split(":");
      const pid = Number(player) as PlayerId;
      const drawn = plan.drawnBacks.get(pid) ?? 0;
      const count = next.players.find((p) => p.id === pid)?.hand.length ?? 0;
      if (drawn > 0 && Number(index) >= count - drawn) {
        const lib = now.anchors.get(`library:${pid}`) ?? before.anchors.get(`library:${pid}`);
        if (lib) return { box: lib.box, fromAnchor: true, anchor: `library:${pid}` };
      }
      return appear;
    }
    const from = c.el.getAttribute("data-motion-from");
    if (from != null) {
      const sourceKey = now.owners.get(Number(from)) ?? before.owners.get(Number(from));
      const source = sourceKey ? now.els.get(sourceKey) ?? before.els.get(sourceKey) : undefined;
      if (source) return { box: source.box, fromAnchor: false };
    }
    return appear;
  }

  private placeBox(place: Place | undefined, a: Frame, b: Frame): Box | null | undefined {
    if (!place || place.kind === "none") return undefined;
    if (place.kind === "fade") return null;
    if (place.kind === "anchor") return (a.anchors.get(place.anchor) ?? b.anchors.get(place.anchor))?.box ?? null;
    const key = a.owners.get(place.id) ?? b.owners.get(place.id);
    return (key ? a.els.get(key) ?? b.els.get(key) : undefined)?.box ?? null;
  }

  // ── Primitives ───────────────────────────────────────────────────────

  private track(animation: Animation): Animation {
    this.running.add(animation);
    const done = () => this.running.delete(animation);
    animation.addEventListener("finish", done);
    animation.addEventListener("cancel", done);
    return animation;
  }

  /** FLIP an element from `from` to where it is now. */
  private move(c: Captured, from: Box, duration: number, delay: number, fromAnchor: boolean): void {
    const dx = from.cx - c.box.cx;
    const dy = from.cy - c.box.cy;
    // A hand is a place, not a card size: a card leaves it at the hand's card height.
    const startEdge = fromAnchor && from.w > from.h * 1.2 ? from.h : longEdge(from);
    const ratio = startEdge / longEdge(c.box);
    const timing: KeyframeAnimationOptions = { duration, delay, easing: EASE_OUT, fill: "backwards" };
    this.track(c.el.animate(
      [{ translate: `${dx}px ${dy}px` }, { translate: "0px 0px" }],
      { ...timing, composite: "add" },
    ));
    if (Number.isFinite(ratio) && Math.abs(ratio - 1) > 0.03) {
      const s = Math.min(1.6, Math.max(0.35, ratio));
      this.track(c.el.animate([{ scale: `${s}` }, { scale: "1" }], timing));
    }
    if (fromAnchor) {
      this.track(c.el.animate([{ opacity: 0.55 }, { opacity: 1, offset: 0.6 }, { opacity: 1 }], timing));
    }
  }

  private fadeIn(el: HTMLElement, delay: number): void {
    this.track(el.animate(
      [{ opacity: 0.35 }, { opacity: 1 }],
      { duration: withinGroup(REDUCED_FADE_MS, delay), delay, easing: "ease-out", fill: "backwards" },
    ));
  }

  /** Full motion, nowhere to come from: settle in place. */
  private appear(el: HTMLElement, delay: number): void {
    this.track(el.animate(
      [{ opacity: 0, scale: "0.92" }, { opacity: 1, scale: "1" }],
      { duration: withinGroup(FADE_MS, delay), delay, easing: EASE_OUT, fill: "backwards" },
    ));
  }

  private pulse(el: HTMLElement, peak: number): void {
    this.track(el.animate([{ scale: `${peak}` }, { scale: "1" }], { duration: PULSE_MS, easing: EASE_OUT }));
  }

  private outline(el: HTMLElement, from: string, to: string, duration: number): void {
    el.animate(
      [
        { outline: `3px solid ${from}`, outlineOffset: "2px" },
        { outline: `3px solid ${to}`, outlineOffset: "2px" },
      ],
      { duration, easing: "ease-out" },
    );
  }

  /** A copy of an element that has left the table, drawn in the motion layer where it was. */
  private ghostOf(c: Captured): HTMLElement | null {
    const layer = this.layer;
    if (!layer) return null;
    const ghost = c.el.cloneNode(true) as HTMLElement;
    for (const node of [ghost, ...ghost.querySelectorAll<HTMLElement>("*")]) {
      for (const attr of MOTION_ATTRS) node.removeAttribute(attr);
      node.removeAttribute("tabindex");
    }
    ghost.setAttribute("aria-hidden", "true");
    ghost.inert = true;
    ghost.classList.remove("tt-m-sent", "tt-m-tap");
    ghost.classList.add("tt-m-ghost");
    const w = c.layoutW || c.box.w;
    const h = c.layoutH || c.box.h;
    Object.assign(ghost.style, {
      position: "absolute",
      left: `${c.box.cx - w / 2}px`,
      top: `${c.box.cy - h / 2}px`,
      width: `${w}px`,
      height: `${h}px`,
      margin: "0",
      translate: "none",
      transition: "none",
    });
    layer.appendChild(ghost);
    this.ghosts.add(ghost);
    return ghost;
  }

  private removeGhost(ghost: HTMLElement): void {
    ghost.remove();
    this.ghosts.delete(ghost);
  }

  private flyGhost(ghost: HTMLElement, from: Box, to: Box, intoHand: boolean): void {
    const dx = to.cx - from.cx;
    const dy = to.cy - from.cy;
    const ratio = intoHand ? 0.8 : Math.min(1, longEdge(to) / longEdge(from));
    const animation = ghost.animate(
      [
        { translate: "0px 0px", scale: "1", opacity: 1 },
        { translate: `${dx * 0.85}px ${dy * 0.85}px`, scale: `${0.15 + ratio * 0.85}`, opacity: 1, offset: 0.8 },
        { translate: `${dx}px ${dy}px`, scale: `${ratio}`, opacity: 0 },
      ],
      { duration: moveDuration(Math.hypot(dx, dy)), easing: EASE_OUT, fill: "forwards" },
    );
    animation.addEventListener("finish", () => this.removeGhost(ghost));
    animation.addEventListener("cancel", () => this.removeGhost(ghost));
  }

  /** Fade a ghost where it stands; full motion also shrinks it a little. */
  private fadeOutGhost(ghost: HTMLElement, full: boolean): void {
    const end: Keyframe = full ? { opacity: 0, scale: "0.94" } : { opacity: 0 };
    const animation = ghost.animate([{ opacity: 1 }, end], { duration: full ? FADE_MS : REDUCED_FADE_MS, easing: "ease-in", fill: "forwards" });
    animation.addEventListener("finish", () => this.removeGhost(ghost));
    animation.addEventListener("cancel", () => this.removeGhost(ghost));
  }

  /**
   * A card with no element of its own at the start (a discard from the
   * opponent's hand, a mill, a land joining a pile): a copy of the face it
   * lands on, or a card back, flies from `from` into `to`.
   */
  private flyFrom(from: Box, to: Captured): void {
    const layer = this.layer;
    if (!layer) return;
    const flyer = document.createElement("div");
    flyer.className = "tt-m-flyer";
    flyer.setAttribute("aria-hidden", "true");
    const face = to.el.querySelector(".tt-face");
    if (face) flyer.appendChild(face.cloneNode(true));
    else flyer.classList.add("tt-m-back");
    const w = to.layoutW || 58;
    const h = to.layoutH || 81;
    Object.assign(flyer.style, { left: `${from.cx - w / 2}px`, top: `${from.cy - h / 2}px`, width: `${w}px`, height: `${h}px` });
    layer.appendChild(flyer);
    this.ghosts.add(flyer);
    const dx = to.box.cx - from.cx;
    const dy = to.box.cy - from.cy;
    const animation = flyer.animate(
      [
        { translate: "0px 0px", opacity: 0 },
        { opacity: 1, offset: 0.2 },
        { opacity: 1, offset: 0.8 },
        { translate: `${dx}px ${dy}px`, opacity: 0 },
      ],
      { duration: moveDuration(Math.hypot(dx, dy)), easing: EASE_OUT, fill: "forwards" },
    );
    animation.addEventListener("finish", () => this.removeGhost(flyer));
    animation.addEventListener("cancel", () => this.removeGhost(flyer));
  }

  /** "−3" beside a life total, summed while changes keep coming, then gone. */
  private lifeChange(player: PlayerId, delta: number, now: Frame, full: boolean): void {
    const anchor = now.anchors.get(`life:${player}`);
    const layer = this.layer;
    if (!anchor || !layer) return;
    if (full) this.pulse(anchor.el, delta < 0 ? 1.12 : 1.08);
    let chip = this.lifeChips.get(player);
    if (chip) {
      window.clearTimeout(chip.timer);
      chip.total += delta;
    } else {
      const el = document.createElement("div");
      el.className = "tt-m-life";
      el.setAttribute("aria-hidden", "true");
      layer.appendChild(el);
      chip = { el, total: delta, timer: 0 };
      this.lifeChips.set(player, chip);
      el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 80, easing: "ease-out" });
    }
    const { el } = chip;
    el.textContent = chip.total > 0 ? `+${chip.total}` : chip.total < 0 ? `−${-chip.total}` : "±0";
    el.classList.toggle("up", chip.total > 0);
    el.classList.toggle("down", chip.total <= 0);
    el.style.left = `${anchor.box.cx + anchor.box.w / 2 - 12}px`;
    el.style.top = `${anchor.box.cy - anchor.box.h / 2 - 10}px`;
    chip.timer = window.setTimeout(() => {
      const fade = el.animate([{ opacity: 1 }, { opacity: 0 }], { duration: LIFE_FADE_MS, easing: "ease-in", fill: "forwards" });
      fade.addEventListener("finish", () => {
        el.remove();
        if (this.lifeChips.get(player)?.el === el) this.lifeChips.delete(player);
      });
    }, LIFE_HOLD_MS);
  }

  // ── Optimistic intents ───────────────────────────────────────────────

  private settleIntents(next: GameState | null): void {
    for (const [id, intent] of this.intents) {
      const obj = next?.objects[String(id)];
      const shown = intent.kind === "tap"
        ? obj?.tapped === true
        : obj == null || obj.zone !== "Hand" || next?.pending_cast?.object_id === id;
      if (shown || !intent.el.isConnected) this.dropIntent(id);
    }
  }

  private dropIntent(id: ObjectId): void {
    const intent = this.intents.get(id);
    if (!intent) return;
    window.clearTimeout(intent.timer);
    intent.el.classList.remove(intent.cls);
    this.intents.delete(id);
  }

  // ── Cleanup ──────────────────────────────────────────────────────────

  private cancelMoves(): void {
    for (const animation of [...this.running]) animation.cancel();
    this.running.clear();
  }

  private clearAll(): void {
    this.cancelMoves();
    for (const ghost of [...this.ghosts]) this.removeGhost(ghost);
    for (const [, chip] of this.lifeChips) {
      window.clearTimeout(chip.timer);
      chip.el.remove();
    }
    this.lifeChips.clear();
    for (const id of [...this.intents.keys()]) this.dropIntent(id);
    this.pending = null;
  }
}

/** One table is on screen at a time. */
export const motionDirector = new MotionDirector();

/** Optimistic feedback for the player's own click; see MotionDirector.intent. */
export function motionIntent(kind: "play" | "tap", id: ObjectId): void {
  motionDirector.intent(kind, id);
}
