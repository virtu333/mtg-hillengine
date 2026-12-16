import { isPassPressPending } from "../components/teamtable/passPress.ts";
import { useGameStore } from "../stores/gameStore";

/**
 * mtg-hillengine fork: one physical input answers one decision.
 *
 * A double-click, or a held Enter, Space or Escape, can outlast the prompt it
 * was meant for: the first click or key press answers it, the next prompt
 * arrives under the pointer or focus, and the second click or the key's
 * auto-repeat answers that one too (a Yes, a Done, "Find nothing", declining
 * an optional target). This listener runs before every other handler (window,
 * capture, installed before React mounts) and drops:
 *
 * - the second and later clicks of a multi-click when the prompt changed
 *   since its first click;
 * - the auto-repeats of a held Enter, Space or Escape, and Space's release,
 *   when the prompt changed since the key went down.
 *
 * A multi-click or held key within one prompt (an X stepper, picking
 * several cards) is untouched, and so is typing in a text field.
 * "The prompt" is the store's `waitingFor`: a new decision is a new object.
 */

const KEYS = new Set(["Enter", " ", "Spacebar", "Escape"]);

type Prompt = ReturnType<typeof useGameStore.getState>["waitingFor"];

const currentPrompt = (): Prompt => useGameStore.getState().waitingFor;

function isTextEntry(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.matches("input, textarea, select");
}

function drop(event: Event): void {
  event.preventDefault();
  event.stopImmediatePropagation();
}

let installed: (() => void) | null = null;

export function installDecisionInputGuard(target: Window = window): () => void {
  if (installed) return installed;
  /** The prompt each held key went down on. */
  const held = new Map<string, Prompt>();
  /** The prompt the first click of the current multi-click landed on. */
  let clickPrompt: Prompt | undefined;

  const onKeyDown = (event: KeyboardEvent) => {
    if (!KEYS.has(event.key) || isTextEntry(event.target)) return;
    if (!event.repeat || !held.has(event.key)) {
      held.set(event.key, currentPrompt());
      return;
    }
    if (held.get(event.key) !== currentPrompt()) drop(event);
  };
  const onKeyUp = (event: KeyboardEvent) => {
    if (!KEYS.has(event.key)) return;
    const downOn = held.get(event.key);
    const wasHeld = held.has(event.key);
    held.delete(event.key);
    // Space clicks on release: not when its press belonged to an earlier prompt.
    // The team table's pass press answers on release itself, against the
    // window it was pressed in (a new prompt object for the same window, from
    // a state refresh, must not swallow it), and keeps the release from
    // clicking anything.
    if (
      wasHeld && (event.key === " " || event.key === "Spacebar") && !isTextEntry(event.target)
      && downOn !== currentPrompt() && !isPassPressPending()
    ) {
      drop(event);
    }
  };
  const onClick = (event: MouseEvent) => {
    if (event.detail <= 0) return; // keyboard activation: the key rules decide
    if (event.detail === 1) {
      clickPrompt = currentPrompt();
      return;
    }
    if (clickPrompt !== undefined && clickPrompt !== currentPrompt()) drop(event);
  };
  const onBlur = () => held.clear();

  target.addEventListener("keydown", onKeyDown, true);
  target.addEventListener("keyup", onKeyUp, true);
  target.addEventListener("click", onClick, true);
  target.addEventListener("blur", onBlur);
  installed = () => {
    target.removeEventListener("keydown", onKeyDown, true);
    target.removeEventListener("keyup", onKeyUp, true);
    target.removeEventListener("click", onClick, true);
    target.removeEventListener("blur", onBlur);
    installed = null;
  };
  return installed;
}
