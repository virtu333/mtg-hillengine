import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/**
 * A seat played over the real wire protocol, without a browser: the
 * opponent in tests where only one side's clicks matter, and the host of
 * sandbox games, whose debug actions set up a board (only a sandbox game's
 * host may send them). It sees exactly what phase-server sends that seat.
 */

type Json = Record<string, unknown>;
// The wire types live in the client's generated adapter types; the harness keeps them loose.
const CLIENT_BUILD = join(dirname(fileURLToPath(import.meta.url)), "../../dist/build.json");
/** Frames per rolling second this seat may send; phase-server drops past 30 per second (RATE_LIMIT_MESSAGES). */
const SEND_BUDGET = 20;

/**
 * The built client's commit. The server refuses a join between seats on
 * different builds, so the protocol seat presents itself as the browser's
 * build (they differ when the client and server were built at different commits).
 */
function browserBuild(): string | null {
  try {
    return (JSON.parse(readFileSync(CLIENT_BUILD, "utf8")) as { build?: string }).build ?? null;
  } catch {
    return null;
  }
}

export type GameAction = { type: string; data?: unknown };
export type GameState = Json & {
  waiting_for: { type: string; data?: Json };
  players: Array<Json & { id: number; hand: number[]; life: number; library: unknown[] }>;
  objects: Record<string, Json & { id: number; name: string; zone: string; controller: number; owner: number; tapped?: boolean; is_token?: boolean }>;
  battlefield: number[];
  stack: Json[];
  turn_number: number;
  phase: string;
  active_player: number;
  game_number?: number;
};

export interface DeckList { main: string[]; sideboard?: string[] }
/** The match's table help (`MatchConfig.assist`); absent means Practice. */
export type Assist = "Practice" | "Rehearsal" | "Review";

/** The formats the workspace sends players to that these tests play (client `TEAM_FORMATS`). */
export type Format = "Standard" | "Modern";

/** The team's rules for a 60-card format, as the client's format registry has them, with the sandbox switch. */
export function formatConfig(format: Format, sandbox: boolean): Json {
  return {
    format, starting_life: 20, min_players: 2, max_players: 2,
    deck_size: { type: "Minimum", data: 60 }, singleton: false, command_zone: false,
    commander_damage_threshold: null, poison_counter_threshold: 10, range_of_influence: null,
    team_based: false, uses_commander: false, supplies_fixed_deck: false,
    sideboard_policy: { type: "Limited", data: 15 }, default_deck_copy_limit: { type: "UpTo", data: 4 },
    allow_debug_actions: sandbox,
  };
}

export function deckData(deck: DeckList): Json {
  return { main_deck: deck.main, sideboard: deck.sideboard ?? [], commander: [] };
}

/** `count` copies of each name, in order. */
export function copies(...entries: Array<[number, string]>): string[] {
  return entries.flatMap(([n, name]) => Array<string>(n).fill(name));
}

/** One snapshot a seat received: the state as sent to it, and the events and log lines that came with it. */
export interface Received {
  state: GameState;
  events: unknown[];
  log: unknown[];
}

export class ProtocolSeat {
  private ws!: WebSocket;
  private queue: Json[] = [];
  private waiters: Array<() => void> = [];
  state: GameState | null = null;
  revision = 0;
  legal: GameAction[] = [];
  player = -1;
  code = "";
  token = "";
  /** Every message received, newest last (type only), for failure messages. */
  readonly seen: string[] = [];
  readonly rejected: Json[] = [];
  gameOver: Json | null = null;
  private heartbeat: ReturnType<typeof setInterval> | undefined;
  /** Why the socket closed, once it has. */
  private closedBy: string | null = null;
  /** ActionNoOp answers received: the server took an action and changed nothing. */
  noOps = 0;
  /** While recording (see `record`), every snapshot received, oldest first. */
  private recording: Received[] | null = null;
  /** The server's address and the session identity a reconnect presents (see `reconnect`). */
  private url = "";
  private fullKey: unknown = null;

  private constructor(readonly name: string) {}

  static async connect(url: string, name: string): Promise<ProtocolSeat> {
    const seat = new ProtocolSeat(name);
    await seat.open(url);
    return seat;
  }

  private open(url: string): Promise<void> {
    this.url = url;
    return new Promise((ok, fail) => {
      const ws = new WebSocket(url);
      this.ws = ws;
      ws.onerror = () => fail(new Error(`${this.name}: could not connect to ${url}`));
      ws.onclose = (event) => {
        // A socket this seat has replaced (`reconnect`) closes quietly.
        if (this.ws !== ws) return;
        clearInterval(this.heartbeat);
        this.closedBy = `socket closed (code ${event.code}${event.reason ? `, ${event.reason}` : ""})`;
        const waiting = this.waiters;
        this.waiters = [];
        waiting.forEach((w) => w());
      };
      ws.onmessage = (event) => {
        const msg = JSON.parse(String(event.data)) as Json;
        this.receive(msg);
        if (msg.type === "ServerHello") {
          const hello = msg.data as Json;
          this.send({
            type: "ClientHello",
            data: { client_version: "e2e", build_commit: browserBuild() ?? String(hello.build_commit), protocol_version: hello.protocol_version },
          });
          // The server drops a socket that stays silent past its budget; ping as the client does.
          const beat = (hello.heartbeat as { ping_interval_ms?: number } | undefined)?.ping_interval_ms ?? 5_000;
          this.heartbeat = setInterval(() => this.send({ type: "Ping", data: { timestamp: Date.now() } }), beat);
          ok();
        }
      };
    });
  }

  private receive(msg: Json): void {
    this.seen.push(String(msg.type));
    const data = (msg.data ?? {}) as Json;
    switch (msg.type) {
      case "GameCreated":
        this.code = String(data.game_code);
        this.token = String(data.player_token);
        break;
      case "SessionAttached":
        this.code = String(data.game_code);
        this.player = Number(data.player_id);
        break;
      case "GameStarted":
        this.player = Number(data.your_player);
        this.take(data);
        break;
      case "StateUpdate":
        this.take(data);
        break;
      case "ActionRejected":
      case "ActionFailed":
      case "RequestRejected":
      case "Error":
        this.rejected.push(msg);
        break;
      case "ActionNoOp":
        this.noOps += 1;
        break;
      case "GameOver":
        this.gameOver = data;
        break;
    }
    this.queue.push(msg);
    const waiting = this.waiters;
    this.waiters = [];
    waiting.forEach((w) => w());
  }

  /** Keeps every snapshot this seat receives from now on, with its events and log lines; returns the list it fills. */
  record(): Received[] {
    this.recording = [];
    return this.recording;
  }

  private take(data: Json): void {
    if (data.full_key) this.fullKey = data.full_key;
    if (this.recording && data.state) {
      this.recording.push({ state: data.state as GameState, events: (data.events as unknown[]) ?? [], log: (data.log_entries as unknown[]) ?? [] });
    }
    if (typeof data.state_revision === "number" && data.state_revision < this.revision) return;
    if (typeof data.state_revision === "number") this.revision = data.state_revision;
    if (data.state) this.state = data.state as GameState;
    if (Array.isArray(data.legal_actions)) this.legal = data.legal_actions as GameAction[];
  }

  /**
   * phase-server allows 30 application frames per socket per second and silently discards the
   * rest when they carry no command id (the browser client's ids get a refusal instead; this
   * seat sends none). Keep under it: at most SEND_BUDGET frames in any rolling second, in order.
   */
  private sentAt: number[] = [];
  private outbox: Json[] = [];
  private flushing: ReturnType<typeof setTimeout> | null = null;

  send(msg: Json): void {
    this.outbox.push(msg);
    this.flush();
  }

  private flush(): void {
    if (this.flushing) return;
    while (this.outbox.length > 0) {
      const now = Date.now();
      this.sentAt = this.sentAt.filter((t) => now - t < 1000);
      if (this.sentAt.length >= SEND_BUDGET) {
        this.flushing = setTimeout(() => { this.flushing = null; this.flush(); }, 1000 - (now - this.sentAt[0]) + 1);
        return;
      }
      const msg = this.outbox.shift()!;
      this.sentAt.push(now);
      if (this.ws.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(msg));
    }
  }

  /** Wait until `check` holds (re-checked on every message), or fail after `ms` with what was seen. */
  async until(what: string, check: () => boolean, ms = 20_000): Promise<void> {
    const deadline = Date.now() + ms;
    while (!check()) {
      const left = deadline - Date.now();
      if (this.closedBy) throw new Error(`${this.name}: ${this.closedBy} while waiting for ${what}`);
      if (left <= 0) {
        throw new Error(`${this.name}: timed out waiting for ${what}; waiting_for=${JSON.stringify(this.state?.waiting_for)} at=${this.where()} rejected=${JSON.stringify(this.rejected.slice(-3))} seen=${this.seen.slice(-12).join(",")}`);
      }
      await new Promise<void>((r) => {
        const t = setTimeout(r, Math.min(left, 250));
        this.waiters.push(() => { clearTimeout(t); r(); });
      });
    }
  }

  /** Drop the socket and come back on a new one, as a player whose connection blipped does. */
  async reconnect(): Promise<void> {
    const started = this.seen.filter((type) => type === "GameStarted").length;
    clearInterval(this.heartbeat);
    if (this.flushing) clearTimeout(this.flushing);
    this.flushing = null;
    this.outbox = [];
    this.sentAt = [];
    this.ws.close();
    await this.open(this.url);
    this.send({ type: "Reconnect", data: { game_code: this.code, player_token: this.token, full_key: this.fullKey } });
    await this.until("GameStarted after reconnecting", () => this.seen.filter((type) => type === "GameStarted").length > started);
  }

  /** Host a game with a fixed code. A sandbox game lets this seat send debug actions. */
  async host(deck: DeckList, opts: { code: string; sandbox?: boolean; match?: "Bo1" | "Bo3"; decklists?: "Open" | "Closed"; assist?: Assist; format?: Format }): Promise<void> {
    this.send({
      type: "CreateGameWithSettings",
      data: {
        deck: deckData(deck),
        display_name: this.name,
        public: false,
        password: null,
        timer_seconds: null,
        player_count: 2,
        match_config: {
          match_type: opts.match ?? "Bo1",
          ...(opts.decklists ? { decklists: opts.decklists } : {}),
          ...(opts.assist ? { assist: opts.assist } : {}),
          // As the start page hosts it: loop shortcuts in Modern games only.
          ...(opts.format === "Modern" ? { loop_detection: { type: "Interactive" } } : {}),
        },
        ai_seats: [],
        format_config: formatConfig(opts.format ?? "Standard", opts.sandbox ?? false),
        requested_code: opts.code,
      },
    });
    const refused = this.rejected.length;
    await this.until("GameCreated", () => this.code !== "" || this.rejected.length > refused);
    if (this.code === "") throw new Error(`${this.name}: hosting refused: ${JSON.stringify(this.rejected.at(-1))}`);
  }

  async join(code: string, deck: DeckList): Promise<void> {
    this.send({
      type: "JoinGameWithPassword",
      data: { game_code: code, deck: deckData(deck), display_name: this.name, password: null },
    });
    const refused = this.rejected.length;
    await this.until("GameStarted", () => this.state !== null || this.rejected.length > refused);
    if (this.state === null) throw new Error(`${this.name}: joining refused: ${JSON.stringify(this.rejected.at(-1))}`);
  }

  /** Send an action made against the revision this seat last saw (as the team client does). */
  act(action: GameAction, expectedRevision: number | null = this.revision): void {
    const frame: Json = { type: "Action", data: { action } };
    if (expectedRevision !== null) frame.expected_revision = expectedRevision;
    this.send(frame);
  }

  /** Act, then wait for the revision to move. */
  async play(action: GameAction): Promise<void> {
    const before = this.revision;
    const rejections = this.rejected.length;
    const noOps = this.noOps;
    this.act(action);
    await this.until(`the result of ${JSON.stringify(action)}`, () => this.revision > before || this.rejected.length > rejections || this.noOps > noOps);
    if (this.rejected.length > rejections) throw new Error(`${this.name}: ${JSON.stringify(action)} refused: ${JSON.stringify(this.rejected.at(-1))}`);
  }

  /**
   * A sandbox debug action (test setup), sent without an expected revision:
   * setup means "do this now", so it must not be refused as made against an
   * older state when the browser seat's own update moved the game just before
   * ("The game moved on ..."), which left the setup step undone.
   */
  async debug(action: GameAction): Promise<void> {
    const before = this.revision;
    const rejections = this.rejected.length;
    const noOps = this.noOps;
    this.act({ type: "Debug", data: action }, null);
    await this.until(`the result of ${JSON.stringify(action)}`, () => this.revision > before || this.rejected.length > rejections || this.noOps > noOps);
    if (this.rejected.length > rejections) throw new Error(`${this.name}: ${JSON.stringify(action)} refused: ${JSON.stringify(this.rejected.at(-1))}`);
  }

  /** Where the game is, for a timeout's message: turn, step, whose turn, the stack. */
  where(): string {
    const g = this.state;
    if (!g) return "no state";
    return `turn ${g.turn_number} ${g.phase} active=${g.active_player} stack=${g.stack.length}`;
  }

  /** Whose answer the game is waiting for, if one player's. */
  waitingSeat(): number | null {
    const data = this.state?.waiting_for.data as { player?: number } | undefined;
    return typeof data?.player === "number" ? data.player : null;
  }

  mine(): boolean {
    return this.waitingSeat() === this.player;
  }

  objectsNamed(name: string, zone?: string): Array<GameState["objects"][string]> {
    return Object.values(this.state?.objects ?? {}).filter((o) => o.name === name && (zone === undefined || o.zone === zone));
  }

  close(): void {
    clearInterval(this.heartbeat);
    if (this.flushing) clearTimeout(this.flushing);
    this.outbox = [];
    this.ws.close();
  }
}
