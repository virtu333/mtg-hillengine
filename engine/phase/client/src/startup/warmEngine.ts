import { getSharedAdapter } from "../adapter/wasm-adapter";
import { isTeamMode, START_PATH } from "../config/teamMode";
import { loadScryfallData } from "../services/scryfall";

/**
 * The team start page always leads to the engine and its card data: a bot or goldfish game
 * plays on them, and a teammate game checks the deck with them. The table then needs the
 * picture catalog, whose parsing holds up the page, so that is done before a hand is on
 * screen too. Best effort: the game page loads each itself, and reports a failure, if this
 * does not finish.
 */
export async function warmEngineForTeamStart(pathname: string = window.location.pathname): Promise<void> {
  if (!isTeamMode() || pathname !== START_PATH) return;
  await getSharedAdapter().warmCardDatabase().catch(() => {});
  await loadScryfallData().catch(() => {});
}
