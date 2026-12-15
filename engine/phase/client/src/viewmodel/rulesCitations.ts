/**
 * Some engine text carries a Comprehensive Rules citation written for
 * developers: "Monarch steal (CR 725.2)", "CR 702.83a: Exalted — +1/+1 until
 * end of turn". Players read card text, not rule numbers, so the citation is
 * dropped wherever such text is shown. Display formatting only: the engine's
 * strings are not changed.
 */

/** "702.49", "702.49a", "121.2a-c", "613.7b/d". */
const RULE = String.raw`\d{3}(?:\.\d+(?:[a-z](?:[-–/][a-z])*)?)?`;
/** "CR 702.49a", "CR 702.175a + CR 702.175b", "CR 613.7b/d", "CR 506.5 and 509.1". */
const CITATION = String.raw`CR\s+${RULE}(?:\s*(?:\+|/|,|&|and)\s*(?:CR\s+)?${RULE})*`;
/** A parenthetical that holds nothing but citations: "(CR 725.2)", "(see CR 506.5)". */
const PARENTHETICAL = new RegExp(String.raw`\s*\((?:see\s+|per\s+)?${CITATION}\s*\)`, "g");
/**
 * A citation used as a label inside a parenthetical that goes on to explain:
 * "(CR 111.7 note: they do)" keeps "(they do)". The label ends at a colon or
 * at a dash with spaces round it, never at the hyphen of a range.
 */
const INNER_LABEL = new RegExp(String.raw`\(\s*${CITATION}(?:\s+note)?(?:\s*:|\s+[—–-])\s*`, "g");
/** A citation used as a label at the start of the text. */
const LEADING = new RegExp(String.raw`^\s*${CITATION}\s*:\s*`);

export function withoutRulesCitations(text: string): string {
  if (!text.includes("CR ")) return text;
  const stripped = text.replace(LEADING, "").replace(PARENTHETICAL, "").replace(INNER_LABEL, "(");
  if (stripped === text) return text;
  return stripped.replace(/\s+([.,;])/g, "$1").replace(/ {2,}/g, " ").trim();
}
