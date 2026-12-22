/** Prototype switch: which looks are on, from localStorage "hill-look". Local only. */
export type Look = "board" | "stack" | "hand" | "felt" | "side" | "log" | "tile" | "full";
export const LOOK: ReadonlySet<string> = new Set((localStorage.getItem("hill-look") ?? "").split(",").filter(Boolean));
export const lookClass = [...LOOK].map((l) => ` look-${l}`).join("");
