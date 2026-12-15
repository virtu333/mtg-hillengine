import type { GameObject, Keyword, KeywordKind, Phase } from "../../adapter/types.ts";
import { counterIconClass, formatCounterType } from "../../viewmodel/cardProps.ts";
import {
  getKeywordDetail,
  getKeywordIconClass,
  getKeywordName,
  isGrantedKeyword,
  sortKeywords,
} from "../../viewmodel/keywordProps.ts";
import type { CardLook } from "./objectMarks.ts";

/**
 * Card states drawn on a battlefield card (design board "Card states",
 * 2026-12-15): counters as coins down the left edge, abilities it gained (and
 * ward with its cost) as coins down the right edge, a P/T pill that says what
 * goes back at the end of the turn. What each state is comes from the engine;
 * this file only decides how it looks.
 */

/** How far each copy in a pile fans out to the right, and how many show. */
export const PILE_STEP = 18;
const PILE_UNDER_MAX = 3;

/** Copies drawn under the top card of a pile of `count`. */
export function pileUnder(count: number): number {
  return Math.min(Math.max(count - 1, 0), PILE_UNDER_MAX);
}

/** Extra row width a pile's fan takes past the top card. */
export function pileFanWidth(count: number): number {
  return pileUnder(count) * PILE_STEP;
}

export interface Coin {
  key: string;
  kind: "plus" | "minus" | "keyword" | "stun" | "other" | "lock";
  /** Mana font class for the symbol, when there is one. */
  icon: string | null;
  text: string;
  /** Shown on a small badge when more than one. */
  count: number;
  title: string;
}

function titleCase(s: string): string {
  return s.replace(/\b\w/g, (c) => c.toUpperCase());
}

/** One coin per kind of counter, then the "doesn't untap" coin. Loyalty stays on the pill. */
export function counterCoins(obj: GameObject, look: CardLook): Coin[] {
  const coins: Coin[] = [];
  for (const [type, n] of Object.entries(obj.counters ?? {})) {
    if (!n || n <= 0 || type === "loyalty") continue;
    const title = `${n} ${formatCounterType(type)} counter${n === 1 ? "" : "s"}`;
    if (type === "P1P1") coins.push({ key: type, kind: "plus", icon: null, text: `+${n}`, count: 1, title });
    else if (type === "M1M1") coins.push({ key: type, kind: "minus", icon: null, text: `−${n}`, count: 1, title });
    else if (type === "stun") coins.push({ key: type, kind: "stun", icon: counterIconClass(type), text: "", count: n, title });
    else {
      // A keyword counter (flying, hexproof, first strike) shows its keyword's symbol.
      const keywordIcon = KEYWORD_COUNTERS.has(type) ? getKeywordIconClass(titleCase(type) as Keyword) : null;
      const icon = keywordIcon ?? counterIconClass(type);
      coins.push({
        key: type,
        kind: keywordIcon ? "keyword" : "other",
        icon,
        text: icon ? "" : type.charAt(0).toUpperCase(),
        count: n,
        title,
      });
    }
  }
  if (look.doesntUntap) {
    coins.push({ key: "untap", kind: "lock", icon: "ms-untap", text: "", count: 1, title: "Doesn't untap during its next untap step" });
  }
  return coins;
}

/** The keyword counters CR 122.1b names, as the engine keys them. */
const KEYWORD_COUNTERS = new Set([
  "flying", "first strike", "double strike", "deathtouch", "decayed", "exalted", "haste", "hexproof",
  "indestructible", "lifelink", "menace", "reach", "shadow", "trample", "vigilance",
]);

export interface AbilityCoin {
  key: string;
  icon: string | null;
  text: string;
  /** It goes back at the end of the turn. */
  brief: boolean;
  title: string;
}

/** The keyword's kind, as the engine names it ("Flying", "Ward"). */
function keywordKind(kw: Keyword): KeywordKind {
  return typeof kw === "string" ? kw : Object.keys(kw)[0];
}

/**
 * Coins for the right edge: keywords it has now but wasn't printed with (from
 * the engine's live badges), and ward with its cost even when printed, since
 * the cost matters whenever it's targeted. A keyword a counter gives is on its
 * counter coin already.
 */
export function abilityCoins(obj: GameObject, badges: readonly Keyword[], look: CardLook): AbilityCoin[] {
  const coins: AbilityCoin[] = [];
  const base = obj.base_keywords ?? [];
  const counterKeywords = new Set(
    Object.entries(obj.counters ?? {})
      .filter(([type, n]) => (n ?? 0) > 0 && KEYWORD_COUNTERS.has(type))
      .map(([type]) => titleCase(type)),
  );
  for (const kw of sortKeywords([...badges])) {
    const name = getKeywordName(kw);
    const ward = name === "Ward";
    if (!ward && !isGrantedKeyword(kw, [...base])) continue;
    if (counterKeywords.has(name)) continue;
    const kind = keywordKind(kw);
    const brief = look.briefKeywords.includes(kind);
    const until = look.combatKeywords.includes(kind) ? " until the end of combat" : " until the end of the turn";
    const detail = getKeywordDetail(kw);
    const icon = protectionIcon(kw) ?? getKeywordIconClass(kw);
    coins.push({
      key: JSON.stringify(kw),
      icon,
      text: ward && detail ? detail.replace(/[{}]/g, "") : icon ? "" : name.slice(0, 2),
      brief,
      title: `${name}${detail ? ` ${detail}` : ""}${brief ? until : ""}`,
    });
  }
  return coins;
}

const PROTECTION_COLORS: Record<string, string> = {
  White: "white",
  Blue: "blue",
  Black: "black",
  Red: "red",
  Green: "green",
};

/** The color a "protection from [color]" keyword names, lowercase. */
export function protectionColor(kw: Keyword): string | null {
  if (typeof kw !== "object" || kw === null || !("Protection" in kw)) return null;
  const target = (kw as { Protection: unknown }).Protection;
  if (typeof target === "object" && target !== null && "Color" in target) {
    return PROTECTION_COLORS[String((target as { Color: unknown }).Color)] ?? null;
  }
  return null;
}

function protectionIcon(kw: Keyword): string | null {
  const color = protectionColor(kw);
  return color ? `ms-ability-protection-${color}` : null;
}

/** Can't be targeted by the opponent, drawn as a lattice: hexproof, shroud, protection. */
export function shieldOf(keywords: readonly Keyword[]): { shield: boolean; color: string | null } {
  let shield = false;
  let color: string | null = null;
  for (const kw of keywords) {
    const name = getKeywordName(kw);
    if (name === "Hexproof" || name === "Shroud" || name.startsWith("Hexproof")) shield = true;
    const c = protectionColor(kw);
    if (c) {
      shield = true;
      color = color ?? c;
    } else if (name === "Protection") shield = true;
  }
  return { shield, color };
}

export function hasKeyword(keywords: readonly Keyword[], name: string): boolean {
  return keywords.some((kw) => getKeywordName(kw) === name);
}

/** Steps of a turn where "can't attack yet" still matters to its controller. */
const BEFORE_ATTACKS: ReadonlySet<Phase> = new Set<Phase>([
  "Untap", "Upkeep", "Draw", "PreCombatMain", "BeginCombat", "DeclareAttackers",
]);

/**
 * A creature that can't attack yet goes quiet on its controller's turn until
 * attackers are declared; on any other turn it doesn't matter, and it never
 * means it can't block.
 */
export function showsCantAttackYet(obj: GameObject, activePlayer: number | undefined, phase: Phase | undefined): boolean {
  return obj.has_summoning_sickness === true && activePlayer === obj.controller && phase != null && BEFORE_ATTACKS.has(phase);
}

export interface PtLook {
  power: number;
  toughness: number;
  /** "up" or "down": a lasting change since printed. "fup"/"fdown": which way this turn's effects moved it. */
  powerClass: string;
  toughnessClass: string;
  /** Something about it goes back at the end of the turn: a violet ring. */
  ring: boolean;
  /** A this-turn change of 3 or more: the pill grows. */
  big: boolean;
  /** Not a creature right now (an uncrewed Vehicle): the numbers fade. */
  dim: boolean;
}

/**
 * The P/T pill. A lasting change colors the number against the printed one
 * (as before); a change that ends this turn fills it in by which way this
 * turn's effects moved it, as the engine measured it, and rings the pill. So
 * a 2/2 with three +1/+1 counters shrunk to 3/3 this turn fills red, though
 * it is above its printed 2/2. Damage is its own coin, so toughness reads as
 * the card's toughness.
 */
export function ptLook(obj: GameObject, look: CardLook): PtLook | null {
  if (obj.power == null || obj.toughness == null) return null;
  const sign = (move: number) => (move > 0 ? "up" : move < 0 ? "down" : "");
  const lasting = (now: number, printed: number | null | undefined) => (printed == null ? "" : sign(now - printed));
  // This turn's move; without the engine's number, fall back to the printed one.
  const brief = (now: number, printed: number | null | undefined, change: number | null) => {
    const move = change ?? (printed == null ? 0 : now - printed);
    return { cls: sign(move) && `f${sign(move)}`, size: Math.abs(move) };
  };
  const briefPower = look.thisTurn.includes("Power");
  const briefToughness = look.thisTurn.includes("Toughness");
  const power = brief(obj.power, obj.base_power, look.powerChange);
  const toughness = brief(obj.toughness, obj.base_toughness, look.toughnessChange);
  // A this-turn change that nets out keeps the number's lasting color.
  const powerClass = (briefPower && power.cls) || lasting(obj.power, obj.base_power);
  const toughnessClass = (briefToughness && toughness.cls) || lasting(obj.toughness, obj.base_toughness);
  const big = (briefPower && power.size >= 3) || (briefToughness && toughness.size >= 3);
  const isCreature = obj.card_types.core_types.includes("Creature");
  return {
    power: obj.power,
    toughness: obj.toughness,
    powerClass,
    toughnessClass,
    ring: briefPower || briefToughness || look.thisTurn.includes("Creature"),
    big,
    dim: !isCreature,
  };
}
