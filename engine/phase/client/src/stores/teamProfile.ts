import type { PhaseStop } from "../adapter/types";
import { useMultiplayerStore } from "./multiplayerStore";
import { usePreferencesStore } from "./preferencesStore";
import { setTeamProfileName, setTeamWorkspaceUrl } from "./teamIdentity";

/**
 * Behind the team workspace's sign-in, nginx passes /api/auth/* to the
 * workspace. There the profile supplies the display name and the stops, and
 * stop changes are saved back to it, so they follow the player to any device.
 * Anywhere else /api/auth/me is not JSON (or not there) and this does nothing.
 */
interface TeamProfile {
  name: string;
  /** The workspace's public address. */
  workspace?: string;
  prefs?: { stops?: PhaseStop[] };
}

const SAVE_DELAY_MS = 800;

/**
 * A ticket to watch `gameCode` on the team's game server, which lets only
 * signed-in profiles spectate. `null` when this client is not behind the team
 * sign-in or the workspace has none to give.
 */
export async function fetchSpectatorTicket(gameCode: string, fetchImpl: typeof fetch = fetch): Promise<string | null> {
  try {
    const res = await fetchImpl(`/api/auth/spectate-ticket?game=${encodeURIComponent(gameCode)}`, {
      credentials: "same-origin",
      headers: { accept: "application/json" },
    });
    if (!res.ok || !res.headers.get("content-type")?.includes("application/json")) return null;
    const body = (await res.json()) as { ticket?: unknown };
    return typeof body?.ticket === "string" && body.ticket ? body.ticket : null;
  } catch {
    return null;
  }
}

export async function loadTeamProfile(fetchImpl: typeof fetch = fetch): Promise<boolean> {
  let profile: TeamProfile;
  try {
    const res = await fetchImpl("/api/auth/me", { credentials: "same-origin", headers: { accept: "application/json" } });
    if (!res.ok || !res.headers.get("content-type")?.includes("application/json")) return false;
    profile = (await res.json()) as TeamProfile;
  } catch {
    return false;
  }
  if (typeof profile?.name !== "string" || !profile.name) return false;

  setTeamProfileName(profile.name);
  setTeamWorkspaceUrl(typeof profile.workspace === "string" ? profile.workspace : null);
  useMultiplayerStore.getState().setDisplayName(profile.name);
  const saved = profile.prefs?.stops;
  if (Array.isArray(saved)) usePreferencesStore.getState().setPhaseStops(saved.map((s) => ({ ...s })));

  let timer: ReturnType<typeof setTimeout> | undefined;
  usePreferencesStore.subscribe((state, prev) => {
    if (state.phaseStops === prev.phaseStops) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      void fetchImpl("/api/auth/me/prefs", {
        method: "PUT",
        credentials: "same-origin",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ stops: usePreferencesStore.getState().phaseStops }),
      }).catch(() => {});
    }, SAVE_DELAY_MS);
  });
  return true;
}
