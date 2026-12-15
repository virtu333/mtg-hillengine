import { useEffect, useMemo, useRef } from "react";

import type { GameObject, Keyword } from "../../adapter/types.ts";
import { useCardRulings, useEngineCardData } from "../../hooks/useEngineCardData.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { shouldRenderCardBack } from "../../viewmodel/cardProps.ts";
import { getKeywordDisplayText, getKeywordName, getKeywordReminderText, sortKeywords } from "../../viewmodel/keywordProps.ts";
import { RichLabel } from "../mana/RichLabel.tsx";
import { CardFace } from "./CardFace.tsx";
import { grantedKeywords, statNote } from "./TableCard.tsx";
import { useTableStore } from "./tableStore.ts";

/**
 * Keywords worth a line of explanation: the ones the rules text names without
 * its own reminder in brackets ("Flying", "Ward {2}"), plus any the permanent
 * has gained. A keyword whose line already explains itself is left alone.
 */
export function keywordHelp(keywords: readonly Keyword[], rulesText: string): { name: string; text: string }[] {
  const lines = rulesText.split("\n");
  const seen = new Set<string>();
  const out: { name: string; text: string }[] = [];
  for (const kw of sortKeywords([...keywords])) {
    const name = getKeywordName(kw);
    if (seen.has(name)) continue;
    seen.add(name);
    const text = getKeywordReminderText(kw);
    if (!text) continue;
    const line = lines.find((l) => l.toLowerCase().includes(name.toLowerCase()));
    if (line && line.includes("(")) continue;
    out.push({ name: getKeywordDisplayText(kw), text });
  }
  return out;
}

function typeLine(obj: GameObject): string {
  const t = obj.card_types;
  const left = [...t.supertypes, ...t.core_types].join(" ");
  return t.subtypes.length ? `${left} — ${t.subtypes.join(" ")}` : left;
}

/**
 * Right-click on any card: its face, full rules text, what its keywords mean,
 * what's different about it right now, and its rulings. Esc, the ×, or a
 * click outside closes it.
 */
export function CardDetail() {
  const detailId = useTableStore((s) => s.detailId);
  const openDetail = useTableStore((s) => s.openDetail);
  const obj = useGameStore((s) => (detailId != null ? s.gameState?.objects[detailId] : undefined));
  const hidden = !obj || shouldRenderCardBack(obj);
  const face = useEngineCardData(hidden || obj.is_token ? null : obj.name);
  const rulings = useCardRulings(hidden || obj.is_token ? null : obj.name);
  const badges = useGameStore((s) =>
    detailId != null ? s.gameState?.derived?.battlefield_keyword_badges?.[String(detailId)] : undefined,
  );

  // Focus moves to the close button while the detail is open and goes back
  // to the card it was opened from.
  const closeRef = useRef<HTMLButtonElement>(null);
  const open = detailId != null && obj != null;
  useEffect(() => {
    if (!open) return;
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    return () => before?.focus();
  }, [open]);

  useEffect(() => {
    if (detailId == null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      e.stopPropagation();
      openDetail(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [detailId, openDetail]);

  const content = useMemo(() => {
    if (!obj || hidden) return null;
    const rulesText = (obj.is_token ? obj.token_rules_text : face?.oracle_text) ?? "";
    const keywords = badges ?? obj.keywords;
    const gained = badges ? grantedKeywords(badges, obj.base_keywords ?? []) : [];
    return {
      paragraphs: rulesText.split("\n").filter(Boolean),
      help: keywordHelp(keywords, rulesText),
      now: [...statNote(obj), ...(gained.length ? [`Has ${gained.join(", ")} (not printed on the card).`] : [])],
    };
  }, [obj, hidden, face, badges]);

  if (detailId == null || !obj) return null;
  const close = () => openDetail(null);
  return (
    <>
      <div className="tt-detail-back" onClick={close} onContextMenu={(e) => { e.preventDefault(); close(); }} />
      <div className="tt-detail" role="dialog" aria-modal="true" aria-label={hidden ? "Face-down card" : obj.name}>
        <div className="tt-detail-face">
          <CardFace obj={obj} size="large" />
        </div>
        <div className="tt-detail-text">
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "flex-start", gap: 12 }}>
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <span className="tt-detail-name">{hidden ? "Face down" : obj.name}</span>
              {!hidden && <span className="tt-detail-type">{typeLine(obj)}</span>}
            </div>
            <button ref={closeRef} type="button" className="tt-detail-x" aria-label="Close" onClick={close}>×</button>
          </div>
          {content && (
            <>
              {content.paragraphs.map((p, i) => (
                <RichLabel key={i} text={p} size="sm" className="tt-detail-p" />
              ))}
              {content.help.length > 0 && (
                <div className="tt-detail-block">
                  {content.help.map((k) => (
                    <span key={k.name} className="tt-detail-kw">
                      <b>{k.name}.</b> {k.text}
                    </span>
                  ))}
                </div>
              )}
              {content.now.length > 0 && (
                <div className="tt-detail-block">
                  {content.now.map((line) => <span key={line} className="tt-detail-now">{line}</span>)}
                </div>
              )}
              {rulings.length > 0 && (
                <div className="tt-detail-block">
                  <span className="tt-detail-head">Rulings</span>
                  {rulings.map((r, i) => <span key={i} className="tt-detail-now">{r.text}</span>)}
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </>
  );
}
