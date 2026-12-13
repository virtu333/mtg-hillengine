const SECOND_PERSON: Record<string, string> = { is: "are", has: "have", does: "do", was: "were" };
// Third-person words that end in "s" but are not verbs.
const NOT_VERBS = new Set(["counters", "its", "his", "this", "as"]);

/** The engine writes "<player> loses 2 life". When the board calls that player
 *  "You", the verb right after the name has to agree: "You lose 2 life". */
export function agreeWithYou(text: string): string {
  const match = /^(\s*)([a-z]+)(.*)$/s.exec(text);
  if (!match) return text;
  const [, lead, word, rest] = match;
  if (NOT_VERBS.has(word)) return text;
  let verb = SECOND_PERSON[word];
  if (!verb) {
    if (word.length < 3 || !word.endsWith("s") || word.endsWith("ss")) return text;
    if (word.endsWith("ies")) verb = `${word.slice(0, -3)}y`;
    else if (/(ches|shes|sses|xes|zes)$/.test(word)) verb = word.slice(0, -2);
    else verb = word.slice(0, -1);
  }
  return `${lead}${verb}${rest}`;
}
