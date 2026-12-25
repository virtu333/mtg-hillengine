import { spawn, type ChildProcess } from "node:child_process";
import { closeSync, existsSync, mkdtempSync, mkdirSync, openSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import type { BrowserContext } from "@playwright/test";

/**
 * Runs the real phase-server (the team's game server) for the team E2E
 * suite, on a free port, with card data built from the engine's committed
 * integration card fixture so the run needs no network.
 *
 * The binary comes from PHASE_SERVER_BIN, else engine/phase/target/{debug,
 * release}/phase-server (whichever exists, debug first).
 */

const ENGINE_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const FIXTURE = join(ENGINE_ROOT, "crates/engine/tests/fixtures/integration_cards");

export function serverBinary(): string {
  const fromEnv = process.env.PHASE_SERVER_BIN;
  if (fromEnv) return fromEnv;
  for (const dir of ["target-e2e/debug", "target/debug", "target/release"]) {
    const candidate = join(ENGINE_ROOT, dir, "phase-server");
    if (existsSync(candidate)) return candidate;
  }
  throw new Error("No phase-server binary: build it (cargo build -p phase-server) or set PHASE_SERVER_BIN");
}

/**
 * card-data.json for the server: every card in the integration fixture, keyed
 * by lowercase name. The card text is copied as is: some fields are u64s that
 * a JSON.parse round trip would round.
 */
function buildDataDir(): string {
  const dir = mkdtempSync(join(tmpdir(), "phase-e2e-data-"));
  const entries: string[] = [];
  for (const name of readdirSync(FIXTURE).filter((n) => n.endsWith(".jsonl")).sort()) {
    for (const line of readFileSync(join(FIXTURE, name), "utf8").split("\n")) {
      if (line.trim() === "") continue;
      const m = /^\{"key":("(?:[^"\\]|\\.)*"),"card":/.exec(line);
      if (!m || !line.trimEnd().endsWith("}")) throw new Error(`${name}: unexpected fixture line ${line.slice(0, 80)}`);
      entries.push(`${m[1]}:${line.trimEnd().slice(m[0].length, -1)}`);
    }
  }
  writeFileSync(join(dir, "card-data.json"), `{${entries.join(",")}}`);
  mkdirSync(join(dir, "logs"));
  return dir;
}

export function freePort(): Promise<number> {
  return new Promise((ok, fail) => {
    const s = createServer();
    s.unref();
    s.on("error", fail);
    s.listen(0, "127.0.0.1", () => {
      const address = s.address();
      s.close(() => (typeof address === "object" && address ? ok(address.port) : fail(new Error("no port"))));
    });
  });
}

export interface RunningServer {
  url: string;
  dataDir: string;
  stop(): Promise<void>;
  /** Everything the server printed, for failure messages. */
  output(): string;
}

/**
 * Start phase-server the way the team deployment runs it (fixed stops), with
 * the hidden-pass hold off so tests don't wait a second on every pass.
 */
export async function startServer(env: Record<string, string> = {}): Promise<RunningServer> {
  const port = await freePort();
  const dataDir = buildDataDir();
  // The server logs to a file, not a pipe: a pipe the test process drains late
  // can fill, and a server blocked on a log write stops answering.
  const logPath = join(dataDir, "server.log");
  const logFd = openSync(logPath, "a");
  const out = () => readFileSync(logPath, "utf8");
  const child: ChildProcess = spawn(serverBinary(), [
    "--port", String(port), "--bind", "127.0.0.1", "--data-dir", dataDir, "--no-data-download",
  ], {
    env: {
      ...process.env,
      PHASE_FIXED_STOPS: "1",
      PHASE_PASS_FLOOR_MS: "0",
      PHASE_GAMES_DB: join(dataDir, "games.db"),
      RUST_LOG: process.env.RUST_LOG ?? "warn",
      ...env,
    },
    stdio: ["ignore", logFd, logFd],
  });
  closeSync(logFd);
  // A worker that dies without afterAll still takes its server with it.
  const killOnExit = () => child.kill("SIGKILL");
  process.on("exit", killOnExit);
  const url = `ws://127.0.0.1:${port}/ws`;
  const deadline = Date.now() + 90_000; // inside the 120 s hook timeout, so a slow start still gets killed
  for (;;) {
    if (child.exitCode !== null) {
      process.off("exit", killOnExit);
      throw new Error(`phase-server exited (${child.exitCode}):\n${out()}`);
    }
    const up = await fetch(`http://127.0.0.1:${port}/health`).then((r) => r.ok, () => false);
    if (up) break;
    if (Date.now() > deadline) {
      child.kill("SIGKILL");
      throw new Error(`phase-server did not come up in 90 s:\n${out()}`);
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  return {
    url,
    dataDir,
    output: () => {
      try {
        return out();
      } catch {
        return "";
      }
    },
    stop: () => new Promise<void>((done) => {
      const finish = () => {
        process.off("exit", killOnExit);
        rmSync(dataDir, { recursive: true, force: true });
        done();
      };
      if (child.exitCode !== null) return finish();
      child.once("exit", finish);
      child.kill("SIGTERM");
      setTimeout(() => child.kill("SIGKILL"), 5_000).unref();
    }),
  };
}

/** The browser's own engine (bot and goldfish games) reads the same cards `server` plays with. */
export async function serveCards(context: BrowserContext, server: RunningServer): Promise<void> {
  await context.route("**/card-data.json", (route) => route.fulfill({ path: join(server.dataDir, "card-data.json"), contentType: "application/json" }));
}
