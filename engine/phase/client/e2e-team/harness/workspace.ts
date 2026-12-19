import type { BrowserContext } from "@playwright/test";

/**
 * A stand-in for the team workspace's HTTP endpoints the table calls: who is
 * signed in, and game notes. Notes are kept in memory per match key, and each
 * endpoint can answer late, to reproduce races between the table's GET and
 * PUT the way a slow workspace would.
 */
export interface NoteRow { game: number; note: string; lossReason?: string }

export class FakeWorkspace {
  readonly notes = new Map<string, Map<number, NoteRow>>();
  /** Every PUT body, in the order it arrived. */
  readonly puts: Array<{ key: string; game: number; note?: string; lossReason?: string }> = [];
  getDelayMs = 0;
  putDelayMs = 0;
  /** Every opening-hand PUT body (the mulligan trainer), in the order it arrived. */
  readonly openingHands: Array<{ key: string; game: number; mulligans?: number; seen?: string[][]; bottom?: string[]; note?: string }> = [];
  /** Opening-hand PUTs for these games get no answer, as a stuck request. */
  readonly hangOpeningHands = new Set<number>();
  /** The opening-hand rows as the workspace keeps them: per key and game, a field a PUT leaves out keeps its value. */
  readonly handRows = new Map<string, Map<number, Record<string, unknown>>>();

  async attach(context: BrowserContext, profileName: string): Promise<void> {
    await context.route("**/api/auth/me", (route) => route.fulfill({ json: { name: profileName } }));
    await context.route("**/api/auth/opening-hands**", async (route) => {
      const req = route.request();
      if (req.method() === "GET") {
        const key = new URL(req.url()).searchParams.get("key") ?? "";
        return route.fulfill({ json: [...(this.handRows.get(key)?.values() ?? [])] }).catch(() => undefined);
      }
      const body = req.postDataJSON() as FakeWorkspace["openingHands"][number];
      this.openingHands.push(body);
      // A stuck request: never answered (the page's own time limit ends it).
      if (this.hangOpeningHands.has(body.game)) return;
      const forKey = this.handRows.get(body.key) ?? new Map<number, Record<string, unknown>>();
      // The real workspace refuses a note written from a note it no longer holds (noteBase); a
      // single table here never makes one, so the stand-in only drops the field.
      const { noteBase: _base, ...fields } = body as typeof body & { noteBase?: unknown };
      const row = { mulligans: 0, seen: [], bottom: [], note: "", later: false, dismissed: false, filed: false, ...forKey.get(body.game), ...fields };
      forKey.set(body.game, row);
      this.handRows.set(body.key, forKey);
      return route.fulfill({ json: row }).catch(() => undefined);
    });
    await context.route("**/api/auth/game-notes**", async (route) => {
      const req = route.request();
      if (req.method() === "GET") {
        const key = new URL(req.url()).searchParams.get("key") ?? "";
        // Read when the request arrives, answer later: what a slow server does.
        const rows = [...(this.notes.get(key)?.values() ?? [])].map((r) => ({ ...r }));
        await new Promise((r) => setTimeout(r, this.getDelayMs));
        return route.fulfill({ json: rows }).catch(() => undefined);
      }
      const body = req.postDataJSON() as { key: string; game: number; note?: string; lossReason?: string };
      await new Promise((r) => setTimeout(r, this.putDelayMs));
      this.puts.push(body);
      const forKey = this.notes.get(body.key) ?? new Map<number, NoteRow>();
      // As the workspace does: a field a save leaves out keeps its saved value.
      const saved = forKey.get(body.game);
      forKey.set(body.game, {
        game: body.game,
        note: body.note ?? saved?.note ?? "",
        lossReason: body.lossReason === undefined ? saved?.lossReason : body.lossReason || undefined,
      });
      this.notes.set(body.key, forKey);
      return route.fulfill({ json: { ok: true } }).catch(() => undefined);
    });
  }

  /** The saved note for a game, whatever the match key (one match per test). */
  noteFor(game: number): NoteRow | undefined {
    for (const rows of this.notes.values()) if (rows.has(game)) return rows.get(game);
    return undefined;
  }
}
