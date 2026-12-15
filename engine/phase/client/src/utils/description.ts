/**
 * Render engine-provided ability descriptions for display.
 *
 * The engine uses `~` as the canonical self-reference token (CR 201.5; the
 * gained-ability sub-case is CR 201.5b, the granted-source exception CR 201.5a).
 * Trigger, replacement, and static descriptions reach the client with `~`
 * in place of the source card's name — e.g. "When ~ enters, draw a card."
 * This helper substitutes `~` back to the source's display name for
 * player-facing UI.
 *
 * Replaces EVERY `~` occurrence, unguarded — the engine emits the token only
 * as a self-reference, and one description can carry several ("{T}, Sacrifice
 * ~: ~ deals 1 damage"). Callers relying on that include costLabel.ts,
 * CardPreview, PermanentCard, StackEntry, TargetingOverlay, TriggerOrderModal,
 * GamePage, and the optional-effect and replacement prompts.
 */
export function renderDescription(description: string, sourceName: string): string {
  return stripRulesCitation(description).replace(/~/g, sourceName);
}

/**
 * mtg-hillengine fork: some synthesized keyword triggers carry their rules
 * citation as a prefix ("CR 702.74a: When this permanent enters, if its evoke
 * cost was paid, sacrifice it."). Card data bakes these in, so the prefix is
 * dropped for display.
 */
export function stripRulesCitation(description: string): string {
  return description.replace(/^CR \d{3}(?:\.\d+[a-z]?)?:\s*/, "");
}
