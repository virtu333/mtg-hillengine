/**
 * Some engine text carries a Comprehensive Rules citation written for
 * developers: "Monarch steal (CR 725.2)", "CR 702.83a: Exalted — +1/+1 until
 * end of turn". Players read card text, not rule numbers, so the citation is
 * dropped wherever such text is shown. Display formatting only: the engine's
 * strings are not changed.
 */

const RULE = String.raw`\d{3}(?:\.\d+[a-z]?)?`;
/** "CR 702.49a", "CR 702.175a + CR 702.175b", "CR 613.7b/d", "CR 506.5 and 509.1". */
const CITATION = String.raw`CR\s+${RULE}(?:\s*(?:\+|/|,|&|and)\s*(?:CR\s+)?${RULE})*`;
/** A parenthetical that opens with a citation, with any note after it. */
const PARENTHETICAL = new RegExp(String.raw`\s*\((?:see\s+|per\s+)?${CITATION}[^()]*\)`, "g");
/** A citation used as a label at the start of the text. */
const LEADING = new RegExp(String.raw`^\s*${CITATION}[a-z/]*\s*:\s*`);

export function withoutRulesCitations(text: string): string {
  if (!text.includes("CR ")) return text;
  const stripped = text.replace(LEADING, "").replace(PARENTHETICAL, "");
  if (stripped === text) return text;
  return stripped.replace(/\s+([.,;])/g, "$1").replace(/ {2,}/g, " ").trim();
}
