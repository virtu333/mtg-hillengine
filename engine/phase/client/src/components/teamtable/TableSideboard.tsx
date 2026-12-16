import { useEffect, useMemo, useRef, useState } from "react";

import type { DeckCardCount, DeckPoolEntry, GameState, MatchScore, PlayerId } from "../../adapter/types.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { usePlayerId } from "../../hooks/usePlayerId.ts";
import { fetchCardData, type ScryfallCard } from "../../services/scryfall.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { CardImage } from "../card/CardImage.tsx";
import { RichLabel } from "../mana/RichLabel.tsx";
import { GameNotes, gameNotesKey } from "./GameNotes.tsx";

type Counts = ReadonlyMap<string, number>;

const COLUMNS: { title: string; has: (c: ScryfallCard | undefined) => boolean }[] = [
  { title: "Lands", has: (c) => !!c && isLand(c) },
  { title: "1", has: (c) => !!c && !isLand(c) && c.cmc <= 1 },
  { title: "2", has: (c) => !!c && !isLand(c) && c.cmc === 2 },
  { title: "3", has: (c) => !!c && !isLand(c) && c.cmc === 3 },
  { title: "4", has: (c) => !!c && !isLand(c) && c.cmc === 4 },
  { title: "5+", has: (c) => !!c && !isLand(c) && c.cmc >= 5 },
  { title: "Other", has: (c) => !c },
];

/** The front face decides: a spell // land card counts as a spell. */
function isLand(c: ScryfallCard): boolean {
  return /\bLand\b/.test(c.type_line.split("//")[0] ?? "");
}
function isCreature(c: ScryfallCard): boolean {
  return /\bCreature\b/.test(c.type_line);
}

const STRIPE: Record<string, string> = { W: "#d8cfa8", U: "#4f86c6", B: "#7a6e69", R: "#c8644b", G: "#4f9a62" };
function stripe(c: ScryfallCard | undefined): string {
  if (!c || isLand(c)) return "#5b6b62";
  const colors = c.colors ?? [];
  if (colors.length > 1) return "#b08d3c";
  return STRIPE[colors[0] ?? ""] ?? "#8a8a8a";
}

function toCounts(entries: readonly DeckPoolEntry[] | undefined): Map<string, number> {
  const m = new Map<string, number>();
  for (const e of entries ?? []) m.set(e.card.name, (m.get(e.card.name) ?? 0) + e.count);
  return m;
}
function total(c: Counts): number {
  let n = 0;
  for (const v of c.values()) n += v;
  return n;
}
function toList(c: Counts): DeckCardCount[] {
  return [...c].filter(([, n]) => n > 0).map(([name, count]) => ({ name, count }));
}

/** Mana value and type for each name, from the local card data (display only). */
function useCardInfo(names: readonly string[]): ReadonlyMap<string, ScryfallCard> {
  const [info, setInfo] = useState<ReadonlyMap<string, ScryfallCard>>(new Map());
  const key = [...names].sort().join("|");
  useEffect(() => {
    let live = true;
    void Promise.all(names.map((n) => fetchCardData(n).then((c) => [n, c] as const).catch(() => null))).then((rows) => {
      if (!live) return;
      setInfo(new Map(rows.filter((r): r is readonly [string, ScryfallCard] => r != null)));
    });
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed by the set of names
  }, [key]);
  return info;
}

export interface Swap {
  name: string;
  n: number;
}

/**
 * Cards brought in and taken out against game 1's main deck, each list by
 * mana value then name (lands first), so the summary reads like a decklist.
 */
export function swapsAgainst(
  base: Counts,
  now: Counts,
  info: ReadonlyMap<string, ScryfallCard> = new Map(),
): { ins: Swap[]; outs: Swap[]; nIn: number; nOut: number } {
  const ins: Swap[] = [];
  const outs: Swap[] = [];
  for (const name of new Set([...base.keys(), ...now.keys()])) {
    const d = (now.get(name) ?? 0) - (base.get(name) ?? 0);
    if (d > 0) ins.push({ name, n: d });
    else if (d < 0) outs.push({ name, n: -d });
  }
  const order = (a: Swap, b: Swap) => {
    const ca = info.get(a.name);
    const cb = info.get(b.name);
    const va = ca ? (isLand(ca) ? -1 : ca.cmc) : 99;
    const vb = cb ? (isLand(cb) ? -1 : cb.cmc) : 99;
    return va - vb || a.name.localeCompare(b.name);
  };
  ins.sort(order);
  outs.sort(order);
  const sum = (l: Swap[]) => l.reduce((a, s) => a + s.n, 0);
  return { ins, outs, nIn: sum(ins), nOut: sum(outs) };
}

function scoreLine(score: MatchScore, me: PlayerId, opponentName: string): string {
  const mine = me === 0 ? score.p0_wins : score.p1_wins;
  const theirs = me === 0 ? score.p1_wins : score.p0_wins;
  if (mine === theirs) return `${mine}–${theirs}`;
  return mine > theirs ? `You lead ${mine}–${theirs}` : `${opponentName} leads ${theirs}–${mine}`;
}

interface TableSideboardProps {
  opponent: PlayerId;
  opponentName: string;
}

/**
 * Sideboarding between games, over the whole table. Both players board at
 * once and in private: the deck by mana value (MTGO style), the sideboard
 * above it, swaps against game 1 in the footer, notes on the game just
 * played, and play or draw for whoever chooses. Ready sends the lists
 * (`SubmitSideboard`); Change takes them back (`WithdrawSideboard`) until
 * both are ready. The engine checks the lists.
 */
export function TableSideboard({ opponent, opponentName }: TableSideboardProps) {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const gameState = useGameStore((s) => s.gameState);
  const me = usePlayerId();

  const keyRef = useRef<string | null>(null);
  keyRef.current = gameNotesKey() ?? keyRef.current;

  if (waitingFor?.type !== "BetweenGamesSideboard" || !gameState) return null;
  const pool = gameState.deck_pools?.find((p) => p.player === me);
  if (!pool) return null;
  // Open decklists: the engine sends the other player's game 1 lists, and only then.
  const theirPool = gameState.deck_pools?.find((p) => p.player === opponent);
  const theirs = theirPool?.match_registered_main?.length
    ? { main: theirPool.match_registered_main, side: theirPool.match_registered_sideboard ?? [] }
    : null;
  const data = waitingFor.data;
  const own = data.pending.find((e) => e.player === me);
  // The game just played, as the engine recorded it, so a reload while boarding still knows.
  const lastGame = gameState.match_games?.at(-1);
  const lostLast = lastGame != null && lastGame.winner != null && lastGame.winner !== me;

  return (
    <Board
      key={`${data.game_number}:${own ? "boarding" : "ready"}`}
      pool={pool}
      gameNumber={data.game_number}
      score={scoreLine(data.score, me, opponentName)}
      own={own ?? null}
      oppReady={!data.pending.some((e) => e.player === opponent)}
      opponentName={opponentName}
      chooser={data.play_draw_chooser === me ? "me" : data.play_draw_chooser === opponent ? "them" : null}
      playFirst={gameState.next_game_play_first}
      matchKey={keyRef.current}
      lostLast={lostLast}
      theirs={theirs}
    />
  );
}

interface BoardProps {
  pool: NonNullable<GameState["deck_pools"]>[number];
  gameNumber: number;
  score: string;
  own: { min_main_deck_size: number; max_sideboard_size: number | null } | null;
  oppReady: boolean;
  opponentName: string;
  chooser: "me" | "them" | null;
  playFirst: boolean | undefined;
  matchKey: string | null;
  lostLast: boolean;
  /** The other player's game 1 lists under open decklists, else null. */
  theirs: { main: readonly DeckPoolEntry[]; side: readonly DeckPoolEntry[] } | null;
}

const PEEK_W = 250;
const PEEK_H = 349;

function Board({ pool, gameNumber, score, own, oppReady, opponentName, chooser, playFirst, matchKey, lostLast, theirs }: BoardProps) {
  const ready = own == null;
  const [showTheirs, setShowTheirs] = useState(false);
  // Game 1's lists: what Reset goes back to and what the swaps are counted against.
  const baseMain = useMemo(() => toCounts(pool.match_registered_main ?? pool.registered_main), [pool]);
  const baseSide = useMemo(() => toCounts(pool.match_registered_sideboard ?? pool.registered_sideboard), [pool]);
  // Start from what this player last sent (or last played).
  const [main, setMain] = useState<Counts>(() => toCounts(pool.current_main));
  const [side, setSide] = useState<Counts>(() => toCounts(pool.current_sideboard));
  const [sent, setSent] = useState(false);
  // While Ready is on its way the lists it sent are the lists: a swap made
  // then would show but never reach the game.
  const locked = ready || sent;
  const [peek, setPeek] = useState<{ name: string; left: number; top: number } | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  // Show the big card beside what the pointer is on, never over the column being read.
  const showPeek = (name: string, el: HTMLElement) => {
    const root = rootRef.current;
    if (!root) return;
    const box = root.getBoundingClientRect();
    const scale = box.width / (root.offsetWidth || box.width) || 1;
    const r = el.getBoundingClientRect();
    const x = (r.left - box.left) / scale;
    const right = (r.right - box.left) / scale;
    const y = (r.top - box.top) / scale;
    const bottom = (r.bottom - box.top) / scale;
    const w = root.offsetWidth;
    const h = root.offsetHeight;
    const inStrip = el.classList.contains("tt-sb-card");
    const left = inStrip ? Math.min(Math.max(x, 16), w - PEEK_W - 16) : right + 12 + PEEK_W <= w - 16 ? right + 12 : x - 12 - PEEK_W;
    const top = inStrip ? bottom + 8 : Math.min(Math.max(y - 40, 16), h - PEEK_H - 96);
    setPeek({ name, left, top });
  };

  const names = useMemo(() => [...new Set([...baseMain.keys(), ...baseSide.keys(), ...main.keys(), ...side.keys()])], [baseMain, baseSide, main, side]);
  const info = useCardInfo(names);

  const move = (name: string, toMain: boolean) => {
    if (locked) return;
    const from = new Map(toMain ? side : main);
    const to = new Map(toMain ? main : side);
    const have = from.get(name) ?? 0;
    if (have <= 0) return;
    from.set(name, have - 1);
    to.set(name, (to.get(name) ?? 0) + 1);
    if (toMain) {
      setSide(from);
      setMain(to);
    } else {
      setMain(from);
      setSide(to);
    }
  };
  const reset = () => {
    if (locked) return;
    setMain(new Map(baseMain));
    setSide(new Map(baseSide));
  };

  const mainN = total(main);
  const sideN = total(side);
  const minMain = own?.min_main_deck_size ?? 0;
  const maxSide = own?.max_sideboard_size ?? null;
  const needChoice = chooser === "me" && playFirst == null;
  const legal = mainN >= minMain && (maxSide == null || sideN <= maxSide);

  const { ins, outs, nIn, nOut } = swapsAgainst(baseMain, main, info);
  const count = (f: (c: ScryfallCard) => boolean) => [...main].reduce((a, [n, k]) => a + (info.get(n) && f(info.get(n)!) ? k : 0), 0);
  const lands = count(isLand);
  const creatures = count((c) => !isLand(c) && isCreature(c));
  const totalLine = info.size > 0
    ? `${mainN} cards · Lands ${lands} · Creatures ${creatures} · Other ${mainN - lands - creatures}`
    : `${mainN} cards`;

  const columns = COLUMNS.map((col) => {
    const rows = names
      .filter((n) => ((main.get(n) ?? 0) > 0 || (baseMain.get(n) ?? 0) > 0) && col.has(info.get(n)))
      .sort((a, b) => (info.get(a)?.cmc ?? 0) - (info.get(b)?.cmc ?? 0) || a.localeCompare(b));
    return { title: col.title, rows, count: rows.reduce((a, n) => a + (main.get(n) ?? 0), 0) };
  }).filter((c) => c.rows.length > 0);
  const sideNames = names.filter((n) => (side.get(n) ?? 0) > 0 || (baseSide.get(n) ?? 0) > 0);

  const submit = () => {
    if (sent || !legal || needChoice) return;
    setSent(true);
    void dispatchAction({ type: "SubmitSideboard", data: { main: toList(main), sideboard: toList(side) } }).finally(() => setSent(false));
  };
  const withdraw = () => {
    if (sent) return;
    setSent(true);
    void dispatchAction({ type: "WithdrawSideboard" }).finally(() => setSent(false));
  };
  const choose = (first: boolean) => void dispatchAction({ type: "ChoosePlayDraw", data: { play_first: first } });

  const readyText = ready
    ? `Waiting for ${opponentName}`
    : needChoice
      ? "Choose play or draw"
      : mainN < minMain
        ? `Add ${minMain - mainN}`
        : maxSide != null && sideN > maxSide
          ? `Sideboard over ${maxSide}`
          : "Ready";

  return (
    <div ref={rootRef} className="tt-sb" role="dialog" aria-label={`Sideboarding for game ${gameNumber}`}>
      <div className="tt-sb-head">
        <span className="tt-sb-score">{score}</span>
        <span className="tt-dig-sub">Game {gameNumber}</span>
        {chooser === "me" ? (
          <div className="tt-seg" role="group" aria-label="Play or draw">
            <button type="button" className={playFirst === true ? "on" : ""} aria-pressed={playFirst === true} onClick={() => choose(true)}>
              Play
            </button>
            <button type="button" className={playFirst === false ? "on" : ""} aria-pressed={playFirst === false} onClick={() => choose(false)}>
              Draw
            </button>
          </div>
        ) : chooser === "them" ? (
          <span className="tt-dig-sub">{opponentName} chooses play or draw</span>
        ) : null}
        <span style={{ flex: 1 }} />
        {theirs && (
          <button
            type="button"
            className={showTheirs ? "tt-sb-theirs on" : "tt-sb-theirs"}
            aria-pressed={showTheirs}
            onClick={() => {
              setPeek(null);
              setShowTheirs((v) => !v);
            }}
          >
            Their list
          </button>
        )}
        <span className={oppReady ? "tt-sb-opp on" : "tt-sb-opp"}>{oppReady ? `${opponentName} is ready` : `${opponentName} is sideboarding`}</span>
      </div>

      {theirs && showTheirs ? (
        <TheirList main={theirs.main} side={theirs.side} opponentName={opponentName} onPeek={showPeek} onLeave={() => setPeek(null)} />
      ) : (
        <>
          <div className="tt-sb-top">
            <div className="tt-sb-side">
              <span className="tt-sb-label">Sideboard · {sideN}</span>
              <div className="tt-sb-cards">
                {sideNames.map((n) => {
                  const k = side.get(n) ?? 0;
                  return (
                    <button
                      key={n}
                      type="button"
                      className={k ? "tt-sb-card" : "tt-sb-card zero"}
                      aria-label={`Bring in one ${n}`}
                      disabled={locked || k === 0}
                      onClick={() => move(n, true)}
                      onMouseEnter={(e) => showPeek(n, e.currentTarget)}
                      onMouseLeave={() => setPeek(null)}
                    >
                      <CardImage cardName={n} size="small" />
                      <span className="tt-sb-n">×{k}</span>
                    </button>
                  );
                })}
              </div>
            </div>
            {matchKey && gameNumber > 1 && (
              <div className="tt-sb-notes">
                <GameNotes matchKey={matchKey} game={gameNumber - 1} lost={lostLast} />
              </div>
            )}
          </div>

          <div className="tt-sb-cols">
            {columns.map((col) => (
              <div key={col.title} className="tt-sb-col">
                <span className="tt-sb-label">
                  {col.title} · {col.count}
                </span>
                {col.rows.map((n) => {
                  const now = main.get(n) ?? 0;
                  const was = baseMain.get(n) ?? 0;
                  const cls = ["tt-sb-bar", now > was ? "up" : now < was ? "dn" : "", now ? "" : "zero"].filter(Boolean).join(" ");
                  return (
                    <div key={n} className={cls} onMouseEnter={(e) => showPeek(n, e.currentTarget)} onMouseLeave={() => setPeek(null)}>
                      <i style={{ background: stripe(info.get(n)) }} />
                      <span className="tt-sb-name">{n}</span>
                      {info.get(n)?.mana_cost ? (
                        <RichLabel text={info.get(n)!.mana_cost.split(" // ")[0]} size="xs" className="tt-sb-cost" />
                      ) : null}
                      {!ready && (
                        <>
                          <button type="button" aria-label={`Move one ${n} to the sideboard`} disabled={sent || now === 0} onClick={() => move(n, false)}>
                            −
                          </button>
                          <button type="button" aria-label={`Bring in one ${n}`} disabled={sent || (side.get(n) ?? 0) === 0} onClick={() => move(n, true)}>
                            +
                          </button>
                        </>
                      )}
                      <span className="tt-sb-x">×{now}</span>
                    </div>
                  );
                })}
              </div>
            ))}
            {(ins.length > 0 || outs.length > 0) && (
              <div className="tt-sb-col tt-sb-changes" aria-label="Changes from game 1">
                <span className="tt-sb-label">
                  Changes · +{nIn} −{nOut}
                </span>
                {ins.map(({ name, n }) => (
                  <button
                    key={`in:${name}`}
                    type="button"
                    className="tt-sb-chg in"
                    aria-label={`Take out one ${name}`}
                    disabled={locked}
                    onClick={() => move(name, false)}
                    onMouseEnter={(e) => showPeek(name, e.currentTarget)}
                    onMouseLeave={() => setPeek(null)}
                  >
                    <b>+{n}</b>
                    {name}
                  </button>
                ))}
                {outs.map(({ name, n }) => (
                  <button
                    key={`out:${name}`}
                    type="button"
                    className="tt-sb-chg out"
                    aria-label={`Put back one ${name}`}
                    disabled={locked}
                    onClick={() => move(name, true)}
                    onMouseEnter={(e) => showPeek(name, e.currentTarget)}
                    onMouseLeave={() => setPeek(null)}
                  >
                    <b>−{n}</b>
                    {name}
                  </button>
                ))}
              </div>
            )}
          </div>

        </>
      )}

      <div className="tt-sb-foot">
        <div className="tt-sb-sum">
          <div>
            <span className={legal ? "tt-sb-total" : "tt-sb-total bad"}>{showTheirs ? `Your deck · ${totalLine}` : totalLine}</span>
            <span className="tt-dig-sub">{nIn + nOut > 0 ? `+${nIn} −${nOut}` : "Same deck as game 1"}</span>
          </div>
        </div>
        <span className="tt-sb-private">Only you see this</span>
        {ready ? (
          <button type="button" className="tt-btn tt-quiet" onClick={withdraw} disabled={sent}>
            Change
          </button>
        ) : showTheirs ? null : (
          // Hidden while their list is up, so it can't be taken for resetting theirs.
          <button type="button" className="tt-btn tt-quiet" onClick={reset} disabled={sent}>
            Reset to game 1
          </button>
        )}
        <button
          type="button"
          className={`tt-btn ${!ready && legal && !needChoice ? "tt-go" : "tt-idle"}`}
          disabled={ready || sent || !legal || needChoice}
          onClick={submit}
        >
          {readyText}
        </button>
      </div>

      {peek && (
        <div className="tt-sb-peek" style={{ left: peek.left, top: peek.top }}>
          <CardImage cardName={peek.name} size="normal" />
        </div>
      )}
    </div>
  );
}

interface TheirListProps {
  main: readonly DeckPoolEntry[];
  side: readonly DeckPoolEntry[];
  opponentName: string;
  onPeek: (name: string, el: HTMLElement) => void;
  onLeave: () => void;
}

/**
 * The other player's game 1 main deck and sideboard, read only, laid out like
 * your own. Under open decklists that is what they registered; what they
 * boarded into since stays theirs (the engine never sends it).
 */
function TheirList({ main, side, opponentName, onPeek, onLeave }: TheirListProps) {
  const mainCounts = useMemo(() => toCounts(main), [main]);
  const sideCounts = useMemo(() => toCounts(side), [side]);
  const names = useMemo(() => [...new Set([...mainCounts.keys(), ...sideCounts.keys()])], [mainCounts, sideCounts]);
  const info = useCardInfo(names);
  const columns = COLUMNS.map((col) => {
    const rows = [...mainCounts.keys()]
      .filter((n) => col.has(info.get(n)))
      .sort((a, b) => (info.get(a)?.cmc ?? 0) - (info.get(b)?.cmc ?? 0) || a.localeCompare(b));
    return { title: col.title, rows, count: rows.reduce((a, n) => a + (mainCounts.get(n) ?? 0), 0) };
  }).filter((c) => c.rows.length > 0);

  return (
    <div className="tt-sb-their" aria-label={`${opponentName}'s game 1 list`}>
      <div className="tt-sb-top">
        <div className="tt-sb-side">
          <span className="tt-sb-label">
            {opponentName}'s sideboard · {total(sideCounts)}
          </span>
          <div className="tt-sb-cards">
            {[...sideCounts].map(([n, k]) => (
              <div key={n} className="tt-sb-card" onMouseEnter={(e) => onPeek(n, e.currentTarget)} onMouseLeave={onLeave}>
                <CardImage cardName={n} size="small" />
                <span className="tt-sb-n">×{k}</span>
              </div>
            ))}
          </div>
        </div>
      </div>
      <div className="tt-sb-cols">
        {columns.map((col) => (
          <div key={col.title} className="tt-sb-col">
            <span className="tt-sb-label">
              {col.title} · {col.count}
            </span>
            {col.rows.map((n) => (
              <div key={n} className="tt-sb-bar" onMouseEnter={(e) => onPeek(n, e.currentTarget)} onMouseLeave={onLeave}>
                <i style={{ background: stripe(info.get(n)) }} />
                <span className="tt-sb-name">{n}</span>
                {info.get(n)?.mana_cost ? (
                  <RichLabel text={info.get(n)!.mana_cost.split(" // ")[0]} size="xs" className="tt-sb-cost" />
                ) : null}
                <span className="tt-sb-x">×{mainCounts.get(n)}</span>
              </div>
            ))}
          </div>
        ))}
      </div>
    </div>
  );
}
