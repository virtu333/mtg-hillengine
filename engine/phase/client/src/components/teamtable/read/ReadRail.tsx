import { useMemo, useRef, useState } from "react";

import type { GameState, PlayerId } from "../../../adapter/types.ts";
import { TEAM_DECKS_FEED_ID } from "../../../config/teamMode.ts";
import { getCachedFeed } from "../../../services/feedPersistence.ts";
import { wantsClosedDecklists } from "../../../adapter/aiHandReading.ts";
import { loadActiveGame, useGameStore } from "../../../stores/gameStore.ts";
import type { FeedDeck } from "../../../types/feed.ts";
import { knownPileCards } from "../../../viewmodel/knownCards.ts";
import { ManaCostSymbols } from "../../mana/ManaCostSymbols.tsx";
import { CardFace } from "../CardFace.tsx";
import { useTableStore } from "../tableStore.ts";
import { NameCard } from "./NameCard.tsx";
import {
  cardKey,
  chanceInHand,
  deckRows,
  hiddenKnown,
  publicCards,
  rankDecks,
  verdictText,
  type DeckRow,
  type HiddenKnown,
  type Mark,
  type RowGroup,
  type Verdict,
} from "./readModel.ts";
import { useGameRead, useReadStore } from "./readStore.ts";
import { useCardInfo } from "./useCardInfo.ts";

/** The panel's width in the table's design pixels. */
export const READ_RAIL_W = 296;

const VERDICT_TONE: Record<Verdict, string> = {
  right: "tt-read-v-right",
  had: "tt-read-v-had",
  has_now: "tt-read-v-quiet",
  called: "tt-read-v-called",
  missed: "tt-read-v-quiet",
};

/** What they have shown or the engine shows this seat, by card: the evidence for which list they are on. */
function evidenceOf(shown: ReadonlyMap<string, { name: string; count: number }>, gameState: GameState, player: PlayerId, viewer: PlayerId) {
  const all = new Map<string, { name: string; count: number }>();
  for (const [key, card] of shown) all.set(key, { ...card });
  const add = (ids: number[]) => {
    for (const id of ids) {
      const name = gameState.objects[id]?.name;
      if (!name) continue;
      const key = cardKey(name);
      const entry = all.get(key);
      if (entry) entry.count += 1;
      else all.set(key, { name: name.split(" // ")[0].trim(), count: 1 });
    }
  };
  add(knownPileCards(gameState, player, "hand", viewer).map((c) => c.id));
  add(knownPileCards(gameState, player, "library", viewer).map((c) => c.id));
  return all;
}

/** The team's decks (ours and the gauntlet), once each. The feed is loaded before a game starts. */
function teamDecks(): FeedDeck[] {
  const names = new Set<string>();
  return (getCachedFeed(TEAM_DECKS_FEED_ID)?.decks ?? []).filter((deck) => {
    if (deck.main.length === 0 || names.has(deck.name)) return false;
    names.add(deck.name);
    return true;
  });
}

/**
 * The bot's list in a bot game with open lists: the deck its seat was dealt,
 * saved with the game when it started. Null in any other game.
 */
function openBotDeckName(gameId: string | null, opponent: PlayerId): string | null {
  const meta = loadActiveGame();
  if (!gameId || meta?.id !== gameId || meta.mode !== "ai") return null;
  const seat = meta.aiSeats?.[opponent - 1];
  if (!seat?.deckName || wantsClosedDecklists(seat.difficulty)) return null;
  return seat.deckName;
}

function oddsLines(row: DeckRow, seen: number, knownCount: number, known: HiddenKnown, pool: number): string[] {
  if (row.group === "Sideboard") return ["In their sideboard. They may have brought it in."];
  if (known.handSize === 0) return ["Their hand is empty."];
  if (known.unknownInHand === 0) {
    return (known.hand.get(row.key) ?? 0) > 0 ? ["In their hand. You've seen it."] : ["Not in their hand: every card there is known."];
  }
  const left = Math.max(0, row.count - seen - knownCount);
  if (left === 0) return ["Every copy is accounted for."];
  const chance = Math.round(100 * chanceInHand(left, pool, known.unknownInHand));
  return [`By count alone, ${chance}% they hold one.`, `${left} of ${row.count} not seen yet.`];
}

function Chevron({ up }: { up: boolean }) {
  return (
    <svg width="10" height="7" viewBox="0 0 10 7" aria-hidden="true">
      <path d={up ? "M1 6l4-4.5L9 6" : "M1 1l4 4.5L9 1"} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function Pips({ total, known, seen, maybe }: { total: number; known: number; seen: number; maybe: boolean }) {
  const open = Math.max(0, total - known - seen);
  const pips: string[] = [
    ...Array.from({ length: open }, () => (maybe ? "tt-read-pip maybe" : "tt-read-pip")),
    ...Array.from({ length: Math.min(known, total) }, () => "tt-read-pip known"),
    ...Array.from({ length: Math.min(seen, Math.max(0, total - known)) }, () => "tt-read-pip seen"),
  ];
  return (
    <span className="tt-read-pips" aria-label={`${total} copies, ${seen} seen${known ? `, ${known} known` : ""}`}>
      {pips.map((cls, i) => (
        <span key={i} className={cls} />
      ))}
    </span>
  );
}

/**
 * The hand-reading practice panel: their likely cards, docked beside the table.
 * Click a name to rule it out, hover for the arrows to lean on it, and leave
 * notes per turn. When their whole hand is seen, the marks are checked.
 */
export function ReadRail({ opponent, me, oppName, height }: { opponent: PlayerId; me: PlayerId; oppName: string; height: number }) {
  const gameState = useGameStore((s) => s.gameState);
  const read = useGameRead();
  const setOpen = useReadStore((s) => s.setOpen);
  const setMark = useReadStore((s) => s.setMark);
  const setWhy = useReadStore((s) => s.setWhy);
  const setDeck = useReadStore((s) => s.setDeck);
  const addNote = useReadStore((s) => s.addNote);
  const peekCard = useTableStore((s) => s.peekCard);
  const unpeekCard = useTableStore((s) => s.unpeekCard);
  const [filter, setFilter] = useState("");
  const [whyFor, setWhyFor] = useState<string | null>(null);
  const [whyText, setWhyText] = useState("");
  const [menu, setMenu] = useState(false);
  const [note, setNote] = useState("");
  const findRef = useRef<HTMLInputElement>(null);

  const turn = gameState?.turn_number ?? 0;
  const gameNumber = gameState?.game_number ?? 1;
  const shown = useMemo(() => publicCards(gameState, opponent), [gameState, opponent]);
  const known = useMemo(() => hiddenKnown(gameState, opponent, me), [gameState, opponent, me]);
  const evidence = useMemo(
    () => (gameState ? evidenceOf(shown, gameState, opponent, me) : new Map<string, { name: string; count: number }>()),
    [gameState, shown, opponent, me],
  );
  const decks = teamDecks();
  const ranked = useMemo(() => rankDecks(decks, evidence), [decks, evidence]);
  const gameId = useGameStore((s) => s.gameId);
  const botDeck = useMemo(() => openBotDeckName(gameId, opponent), [gameId, opponent]);
  const listed = (name: string | null) => !!name && decks.some((d) => d.name === name);
  const deckName = listed(read.deck) ? read.deck : listed(botDeck) ? botDeck : evidence.size > 0 ? ranked[0] ?? null : null;
  const deck = decks.find((d) => d.name === deckName) ?? null;
  const names = useMemo(
    () => [...(deck?.main ?? []), ...(deck?.sideboard ?? [])].map((entry) => entry.name).concat([...evidence.values()].map((c) => c.name)),
    [deck, evidence],
  );
  const info = useCardInfo(names);
  const rows = useMemo(() => deckRows(deck, info, gameNumber, evidence), [deck, info, gameNumber, evidence]);
  const pool = known.librarySize + known.unknownInHand - [...known.library.values()].reduce((a, b) => a + b, 0);

  const query = filter.trim().toLowerCase();
  const visible = query ? rows.filter((row) => row.name.toLowerCase().includes(query)) : rows;
  const groups: { group: RowGroup; rows: DeckRow[] }[] = [];
  for (const row of visible) {
    const last = groups[groups.length - 1];
    if (last?.group === row.group) last.rows.push(row);
    else groups.push({ group: row.group, rows: [row] });
  }

  const markAt = (row: DeckRow, mark: Mark | null) => {
    setMark(row.key, row.name, mark, { turn, draws: read.draws, seen: shown.get(row.key)?.count ?? 0 });
    if (mark === "out") {
      setWhyFor(row.key);
      setWhyText("");
    } else if (whyFor === row.key) setWhyFor(null);
  };
  const toggle = (row: DeckRow, mark: Mark) => markAt(row, read.marks[row.key]?.mark === mark ? null : mark);

  // Their hand, left to right: cards this seat knows, then backs. Leaned-on cards
  // sit on the first backs as guesses; backs that arrived after their hand was
  // last fully seen carry the turn they came.
  const handIds = gameState?.players[opponent]?.hand ?? [];
  const knownIds = new Set(knownPileCards(gameState, opponent, "hand", me).map((c) => c.id));
  const knownObjs = handIds.filter((id) => knownIds.has(id)).map((id) => gameState!.objects[id]).filter(Boolean);
  const guesses = Object.values(read.marks).filter((m) => m.mark === "up").map((m) => m.name);
  const backs = Math.max(0, handIds.length - knownObjs.length);
  const stamps = read.slots && read.slots.length === backs ? read.slots : null;
  const topId = knownPileCards(gameState, opponent, "library", me).find((c) => c.index === 0)?.id;
  const topObj = topId != null ? gameState?.objects[topId] : undefined;
  const topHidden = !topObj && gameState?.players[opponent]?.can_look_at_top_of_library === true;
  const check = read.check && read.check.turn === turn ? read.check : null;

  const notesByTurn: { label: string; lines: string[] }[] = [];
  for (const n of read.notes) {
    const label = `Turn ${n.turn} · ${n.who}`;
    const last = notesByTurn[notesByTurn.length - 1];
    if (last?.label === label) last.lines.push(n.text);
    else notesByTurn.push({ label, lines: [n.text] });
  }
  const whoNow = gameState?.active_player === me ? "You" : oppName;

  return (
    <aside className="tt-read" style={{ width: READ_RAIL_W, height }} aria-label="Your read of their hand">
      <div className="tt-read-head">
        <button type="button" className="tt-read-deck" aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu(!menu)}>
          <span>{deckName ?? "Their deck"}</span>
          <Chevron up={false} />
        </button>
        <button type="button" className="tt-read-x" aria-label="Close the read" onClick={() => setOpen(false)}>
          ×
        </button>
      </div>
      {menu && (
        <div className="tt-read-menu" role="menu">
          {ranked.map((name) => (
            <button
              key={name}
              type="button"
              role="menuitemradio"
              aria-checked={name === deckName}
              className={name === deckName ? "on" : undefined}
              onClick={() => {
                setDeck(name);
                setMenu(false);
              }}
            >
              {name}
            </button>
          ))}
          {read.deck && (
            <button type="button" role="menuitem" className="tt-read-menu-auto" onClick={() => { setDeck(null); setMenu(false); }}>
              Let the panel guess
            </button>
          )}
        </div>
      )}

      <div className="tt-read-hand">
        {knownObjs.map((obj) => (
          <div key={obj.id} className="tt-read-slotwrap">
            <div className="tt-read-slot known" title={obj.name}>
              <CardFace obj={obj} size="small" />
            </div>
            <span />
          </div>
        ))}
        {Array.from({ length: backs }, (_, i) => {
          const guess = guesses[i];
          const stamp = stamps?.[i];
          return (
            <div key={`b${i}`} className="tt-read-slotwrap">
              <div className={guess ? "tt-read-slot guess" : "tt-read-slot back"} title={guess ? `${guess}?` : undefined}>
                {guess ? <div className="tt-face"><NameCard name={guess} /></div> : <i />}
              </div>
              <span>{stamp != null ? `T${stamp}` : ""}</span>
            </div>
          );
        })}
        {(topObj || topHidden) && (
          <>
            <span className="tt-read-divide" />
            <div className="tt-read-slotwrap">
              <div className={topObj ? "tt-read-slot top" : "tt-read-slot back hidden-top"} title={topObj ? `${topObj.name}, their next draw` : "Their top card. They can see it; you can't."}>
                {topObj ? <CardFace obj={topObj} size="small" /> : <i />}
              </div>
              <span className="tt-read-top">Top</span>
            </div>
          </>
        )}
      </div>

      {check && (
        <div className="tt-read-check">
          <div className="tt-read-check-head">{check.lines.length ? `${check.source} checked your read` : `${check.source}: no marks to check`}</div>
          {check.lines.map((line) => (
            <div key={line.name} className="tt-read-check-line">
              <span>{line.name}</span>
              <span className={VERDICT_TONE[line.verdict]}>{verdictText(line)}</span>
            </div>
          ))}
        </div>
      )}

      <div className="tt-read-find">
        <input
          ref={findRef}
          value={filter}
          placeholder="Find a card"
          aria-label="Find a card"
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              setFilter("");
              findRef.current?.blur();
            }
            if (e.key === "Enter" && query) {
              const target = visible.find((row) => read.marks[row.key]?.mark !== "out" && row.group !== "Other cards");
              if (target) markAt(target, "out");
              setFilter("");
            }
          }}
        />
      </div>

      <div className="tt-read-list">
        {deck == null && rows.length === 0 && (
          <div className="tt-read-pick">
            {decks.map((d) => (
              <button key={d.name} type="button" onClick={() => setDeck(d.name)}>
                {d.name}
              </button>
            ))}
          </div>
        )}
        {groups.map(({ group, rows: groupRows }) => (
          <div key={group}>
            <div className="tt-read-grp">{group}</div>
            {groupRows.map((row) => {
              const mark = read.marks[row.key];
              const seen = shown.get(row.key)?.count ?? 0;
              const inHand = known.hand.get(row.key) ?? 0;
              const inLibrary = known.library.get(row.key) ?? 0;
              const knownCount = inHand + inLibrary;
              const total = Math.max(row.count, seen + knownCount);
              const accounted = seen + knownCount >= total;
              const age = mark ? Math.max(0, read.draws - mark.draws) : 0;
              const isTop = known.top?.key === row.key;
              const cls = [
                "tt-read-name",
                mark?.mark === "out" ? `out age${Math.min(age, 3)}` : "",
                mark?.mark === "up" ? "up" : "",
                mark?.mark === "down" ? "down" : "",
                inHand ? "known" : "",
                !inHand && accounted ? "dim" : "",
              ].filter(Boolean).join(" ");
              const cost = info.get(row.key)?.cost;
              const odds = oddsLines(row, seen, knownCount, known, pool);
              return (
                <div key={row.key}>
                  <div
                    className="tt-read-row"
                    onMouseEnter={() => peekCard(row.name, odds)}
                    onMouseLeave={() => unpeekCard(row.name)}
                  >
                    <span className={`tt-read-gl${mark?.mark === "up" ? " up" : ""}`}>
                      {mark?.mark === "up" ? <Chevron up /> : mark?.mark === "down" ? <Chevron up={false} /> : inHand ? <span className="tt-read-dot" /> : isTop ? <span className="tt-read-ring" /> : null}
                    </span>
                    <button
                      type="button"
                      className={cls}
                      aria-pressed={mark?.mark === "out"}
                      title={mark?.mark === "out" ? "Ruled out. Click to undo." : "Click to rule out"}
                      onClick={() => toggle(row, "out")}
                    >
                      <span className="tt-read-n">{row.name}</span>
                      {cost && cost.type !== "NoCost" && <ManaCostSymbols cost={cost} size="xs" className="tt-read-cost" />}
                    </button>
                    <Pips total={total} known={knownCount} seen={seen} maybe={row.group === "Sideboard"} />
                    <span className="tt-read-lean">
                      <button type="button" aria-label={`${row.name} is likely`} aria-pressed={mark?.mark === "up"} onClick={() => toggle(row, "up")}>
                        <Chevron up />
                      </button>
                      <button type="button" aria-label={`${row.name} is less likely`} aria-pressed={mark?.mark === "down"} onClick={() => toggle(row, "down")}>
                        <Chevron up={false} />
                      </button>
                    </span>
                  </div>
                  {whyFor === row.key && mark ? (
                    <input
                      className="tt-read-why-in"
                      autoFocus
                      value={whyText}
                      placeholder="Why? (Enter to save, Esc to skip)"
                      aria-label={`Why ${row.name}`}
                      onChange={(e) => setWhyText(e.target.value)}
                      onBlur={() => {
                        if (whyText.trim()) setWhy(row.key, whyText);
                        setWhyFor(null);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          setWhy(row.key, whyText);
                          setWhyFor(null);
                        }
                        if (e.key === "Escape") {
                          e.stopPropagation();
                          setWhyText("");
                          setWhyFor(null);
                        }
                      }}
                    />
                  ) : (
                    mark && (mark.why || age > 0) && (
                      <div className="tt-read-why">
                        <b>T{mark.turn}</b>
                        {mark.why}
                        {age > 0 && <span>{mark.why ? " · " : ""}{age} {age === 1 ? "draw" : "draws"} since</span>}
                      </div>
                    )
                  )}
                </div>
              );
            })}
          </div>
        ))}
      </div>

      <div className="tt-read-notes">
        {notesByTurn.map((group, i) => (
          <div key={`${group.label}-${i}`} className="tt-read-note">
            <span>{group.label}</span>
            {group.lines.map((line, j) => (
              <p key={j}>{line}</p>
            ))}
          </div>
        ))}
        <input
          value={note}
          placeholder={`Note for turn ${turn}`}
          aria-label="Add a note"
          onChange={(e) => setNote(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && note.trim()) {
              addNote({ turn, who: whoNow, text: note.trim() });
              setNote("");
            }
            if (e.key === "Escape") e.stopPropagation();
          }}
        />
      </div>
    </aside>
  );
}
