import type { ReactNode } from "react";

import { isManaSymbolShard } from "../../services/scryfall.ts";
import { withoutRulesCitations } from "../../viewmodel/rulesCitations.ts";
import { ManaSymbol } from "./ManaSymbol.tsx";

interface RichLabelProps {
  text: string;
  size?: "xs" | "sm" | "md" | "lg";
  className?: string;
}

const SYMBOL_PATTERN = /\{([^{}]+)\}/g;

/**
 * Flatten brace notation to the text `RichLabel` renders visually.
 *
 * `RichLabel` swaps every recognized shard for a `ManaSymbol` image whose alt
 * text is the bare shard, and leaves an unrecognized one in braces. An
 * `aria-label` cannot hold that markup, so it has to carry the same flattening
 * or the announced name says "brace C brace" where the visible line says "C".
 * It lives beside the component so the two cannot drift apart.
 */
export function flattenRichLabel(text: string): string {
  return withoutRulesCitations(text).replace(SYMBOL_PATTERN, (braced, shard: string) =>
    isManaSymbolShard(shard) ? shard : braced,
  );
}

export function RichLabel({ text, size = "sm", className }: RichLabelProps) {
  // Engine text can carry a developer's rules citation; players never see it.
  const parts = withoutRulesCitations(text).split(SYMBOL_PATTERN);
  const out: ReactNode[] = [];
  // Odd indexes are the brace contents. A run of symbols, with the word or
  // bracket touching it on either side, is kept on one line: "({1}{U}{B})"
  // never breaks between its pips.
  let i = 0;
  while (i < parts.length) {
    const isSymbol = (j: number) => j % 2 === 1 && isManaSymbolShard(parts[j]);
    if (i % 2 === 0) {
      let text = parts[i];
      // The last word of this text joins a symbol run that follows directly.
      if (isSymbol(i + 1)) {
        const split = /^([\s\S]*?)(\S*)$/.exec(text)!;
        if (split[1]) out.push(split[1]);
        text = split[2];
        const run: ReactNode[] = text ? [text] : [];
        let j = i + 1;
        while (j < parts.length) {
          if (isSymbol(j)) {
            run.push(<ManaSymbol key={j} shard={parts[j]} size={size} className="align-[-0.125em]" />);
            j += 1;
          } else if (j % 2 === 0 && parts[j] === "" && isSymbol(j + 1)) {
            j += 1;
          } else {
            break;
          }
        }
        // j is now a text part (or past the end): its first word joins the run.
        if (j < parts.length && j % 2 === 0) {
          const after = /^(\S*)([\s\S]*)$/.exec(parts[j])!;
          if (after[1]) run.push(after[1]);
          parts[j] = after[2];
        }
        out.push(<span key={`run${i}`} className="whitespace-nowrap">{run}</span>);
        i = j;
        continue;
      }
      if (text) out.push(text);
      i += 1;
      continue;
    }
    // A brace group that isn't a known symbol stays as written.
    out.push(isSymbol(i) ? <ManaSymbol key={i} shard={parts[i]} size={size} className="align-[-0.125em]" /> : `{${parts[i]}}`);
    i += 1;
  }
  return <span className={className}>{out}</span>;
}
